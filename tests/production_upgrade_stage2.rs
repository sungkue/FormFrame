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
            "formframe_p2_{name}_{}_{}",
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
    child.stdin.take().unwrap().write_all(job.as_bytes()).unwrap();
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
                Val::Num(std::str::from_utf8(&self.b[start..self.i]).unwrap().parse().unwrap())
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
    if *res != Val::Null {
        res.clone()
    } else {
        root
    }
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

/// Gate failure entry for `metric`, if any (`failures` is absent on PASS).
fn failure<'a>(g: &'a Val, metric: &str) -> Option<&'a Val> {
    match g.get("failures") {
        Val::Arr(items) => items.iter().find(|f| f.get("metric").as_str() == metric),
        _ => None,
    }
}

fn vec3(v: &Val) -> [f64; 3] {
    let a = v.as_arr();
    [a[0].as_f64(), a[1].as_f64(), a[2].as_f64()]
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

#[test]
fn scenario_a_hand_box_partial_dip_then_complete_containment() {
    let tmp = TempDir::new("scen_a");
    let glb = tmp.path().join("hand_box.glb");

    let mut bin = Vec::new();
    // Skinned RightHand box [x:-0.05..0.05, y:1.05..1.13, z:-0.05..0.05] (bottom at y=1.05 at rest!)
    let (hp, hn, hi, h_min, h_max) = closed_box_data([-0.05, 1.05, -0.05], [0.05, 1.13, 0.05]);
    let mut hj = Vec::new();
    let mut hw = Vec::new();
    for _ in 0..8 {
        hj.extend_from_slice(&[0u16, 0, 0, 0]);
        hw.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
    }
    let hp_bv = push_f32(&mut bin, &hp);
    let hn_bv = push_f32(&mut bin, &hn);
    let hi_bv = push_u16(&mut bin, &hi);
    let hj_bv = push_u16(&mut bin, &hj);
    let hw_bv = push_f32(&mut bin, &hw);
    let ibm_bv = push_f32(&mut bin, &mat4_trans([0.0, -1.09, 0.0]));

    // Rigid PropBox [x:-0.25..0.25, y:0.0..1.00, z:-0.25..0.25] (top face at y=1.00)
    let (bp, bn, bi, b_min, b_max) = closed_box_data([-0.25, 0.0, -0.25], [0.25, 1.00, 0.25]);
    let bp_bv = push_f32(&mut bin, &bp);
    let bn_bv = push_f32(&mut bin, &bn);
    let bi_bv = push_u16(&mut bin, &bi);

    // 31 frames (0..=30 @ 32fps; exact IEEE-754 floats): frames 15..=20 hand dips -0.08m (3.0cm below y=1.00,
    // surfaces cross); frames 21..=25 it sinks -0.20m so the whole hand [y 0.85..0.93] is buried inside the
    // crate with ZERO triangle crossings (centred on x=z=0, i.e. on the crate's face diagonals).
    let times: Vec<f32> = (0..=30).map(|f| f as f32 / 32.0).collect();
    let mut hand_t = Vec::with_capacity(31 * 3);
    for f in 0..=30 {
        let dip = match f {
            15..=20 => -0.08,
            21..=25 => -0.20,
            _ => 0.0,
        };
        hand_t.extend_from_slice(&[0.0, 1.09 + dip, 0.0]);
    }
    let t_bv = push_f32(&mut bin, &times);
    let ht_bv = push_f32(&mut bin, &hand_t);

    let bvs = [
        hp_bv, hn_bv, hi_bv, hj_bv, hw_bv, ibm_bv, bp_bv, bn_bv, bi_bv, t_bv, ht_bv,
    ];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
        .collect();

    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1,2]}}],
  "nodes":[
    {{"name":"mixamorig:RightHand","translation":[0,1.09,0]}},
    {{"name":"RightHandMesh","mesh":0,"skin":0}},
    {{"name":"PropBox","mesh":1}}
  ],
  "skins":[{{"joints":[0],"inverseBindMatrices":5}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":3,"componentType":5123,"count":8,"type":"VEC4"}},
    {{"bufferView":4,"componentType":5126,"count":8,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":1,"type":"MAT4"}},
    {{"bufferView":6,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":7,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":8,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":9,"componentType":5126,"count":31,"type":"SCALAR","min":[0],"max":[0.9375]}},
    {{"bufferView":10,"componentType":5126,"count":31,"type":"VEC3"}}
  ],
  "meshes":[
    {{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":3,"WEIGHTS_0":4}},"indices":2}}]}},
    {{"primitives":[{{"attributes":{{"POSITION":6,"NORMAL":7}},"indices":8}}]}}
  ],
  "animations":[{{"name":"dip","samplers":[{{"input":9,"output":10,"interpolation":"STEP"}}],"channels":[{{"sampler":0,"target":{{"node":0,"path":"translation"}}}}]}}]
}}"#,
        bin.len(),
        bv_json.join(","),
        h_min[0],
        h_min[1],
        h_min[2],
        h_max[0],
        h_max[1],
        h_max[2],
        b_min[0],
        b_min[1],
        b_min[2],
        b_max[0],
        b_max[1],
        b_max[2],
    );
    fs::write(&glb, build_glb(&doc, &bin)).unwrap();

    let gate_str = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"dip","fps":32,"output_mode":"gate","thresholds":{{"jitter_m_s2":{{"warn":50000,"fail":100000,"direction":"max"}}}}}}"#,
        esc_path(&glb)
    ));
    let gate_slice = result_slice(&gate_str);
    assert!(gate_slice.len() <= 1800, "gate exceeded budget: {gate_slice}");
    let g = parse_result(&gate_str);
    assert_eq!(g.get("status").as_str(), "FAIL", "scenario A gate: {gate_str}");
    let pen = g
        .get("failures")
        .as_arr()
        .iter()
        .find(|f| f.get("metric").as_str() == "mesh_penetration_cm")
        .expect("missing mesh_penetration_cm in gate failures");
    let pair = pen.get("pair").as_str();
    assert!(pair.contains("RightHandMesh") && pair.contains("PropBox"), "unexpected pair {pair}");
    // No gap at 21-25: containment frames are caught by the 3-axis parity point-in-mesh vote.
    assert_eq!(pen.get("frames").as_str(), "15-25");
    // Buried peak: hand bottom (y 0.85) is 15 cm from the nearest exterior wall (crate top y 1.00).
    let depth = pen.get("max_val").as_f64();
    assert!((depth - 15.0).abs() <= 0.25, "expected ~15.0 cm escape depth, got {depth} cm");
    assert!((21..=25).contains(&(pen.get("peak_frame").as_f64() as usize)));
    let fix = pen.get("fix");
    assert_eq!(fix.get("move").as_str(), "RightHandMesh", "{gate_str}");
    let esc = vec3(fix.get("escape_vector_cm"));
    assert!((esc[1] - 15.0).abs() <= 0.25 && esc[0].abs() < 0.2 && esc[2].abs() < 0.2, "escape {esc:?}");

    // Partial-dip-only window still reports the 3.0 cm surface-crossing depth.
    let adv_str = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"dip","fps":32,"mesh_penetration":{{"exclude_pairs":[{{"pair":["RightHandMesh","PropBox"],"frames":[21,25]}}]}},"thresholds":{{"jitter_m_s2":{{"warn":50000,"fail":100000,"direction":"max"}}}}}}"#,
        esc_path(&glb)
    ));
    let adv = parse_result(&adv_str);
    let p = &adv.get("mesh_penetrations").as_arr()[0];
    assert_eq!(p.get("frame_ranges").as_str(), "15-20");
    assert!((p.get("max_depth_cm").as_f64() - 3.0).abs() <= 0.25, "{adv_str}");
}

#[test]
fn scenario_b_bottle_neck_through_open_shell_mask_4cm() {
    let tmp = TempDir::new("scen_b");
    let glb = tmp.path().join("bottle_mask.glb");

    let mut bin = Vec::new();
    // OPEN single-layer skinned Mask shell (no back face, not watertight): front face at z = +0.12
    let (mp, mn, mi, m_min, m_max) = closed_box_data([-0.11, 1.53, -0.11], [0.11, 1.77, 0.12]);
    let mi = mi[6..].to_vec(); // drop the -Z (back) face -> 10 tris, open shell
    let mut mj = Vec::new();
    let mut mw = Vec::new();
    for _ in 0..8 {
        mj.extend_from_slice(&[0u16, 0, 0, 0]);
        mw.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
    }
    let mp_bv = push_f32(&mut bin, &mp);
    let mn_bv = push_f32(&mut bin, &mn);
    let mi_bv = push_u16(&mut bin, &mi);
    let mj_bv = push_u16(&mut bin, &mj);
    let mw_bv = push_f32(&mut bin, &mw);
    let ibm_bv = push_f32(&mut bin, &mat4_trans([0.0, -1.65, 0.0]));

    // Narrow BottleNeck prop mesh (3x3x18cm stick) hovering in front of face at z = +0.16..0.34,
    // then in frames 8..=14 translates -0.08m in Z so front tip goes to z = +0.08 (4.0 cm inside Mask front z=+0.12!)
    let (np, nn, ni, n_min, n_max) = closed_box_data([-0.02, -0.02, 0.0], [0.02, 0.02, 0.18]);
    let np_bv = push_f32(&mut bin, &np);
    let nn_bv = push_f32(&mut bin, &nn);
    let ni_bv = push_u16(&mut bin, &ni);

    let times: Vec<f32> = (0..=20).map(|f| f as f32 / 32.0).collect();
    let mut bottle_t = Vec::with_capacity(21 * 3);
    for f in 0..=20 {
        let z = if (8..=14).contains(&f) { 0.08 } else { 0.16 };
        bottle_t.extend_from_slice(&[0.0, 1.65, z]);
    }
    let t_bv = push_f32(&mut bin, &times);
    let bt_bv = push_f32(&mut bin, &bottle_t);

    let bvs = [
        mp_bv, mn_bv, mi_bv, mj_bv, mw_bv, ibm_bv, np_bv, nn_bv, ni_bv, t_bv, bt_bv,
    ];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
        .collect();
    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1,2]}}],
  "nodes":[
    {{"name":"mixamorig:Head","translation":[0,1.65,0]}},
    {{"name":"MaskMesh","mesh":0,"skin":0}},
    {{"name":"BottleNeckProp","mesh":1,"translation":[0,1.65,0.16]}}
  ],
  "skins":[{{"joints":[0],"inverseBindMatrices":5}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":30,"type":"SCALAR"}},
    {{"bufferView":3,"componentType":5123,"count":8,"type":"VEC4"}},
    {{"bufferView":4,"componentType":5126,"count":8,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":1,"type":"MAT4"}},
    {{"bufferView":6,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":7,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":8,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":9,"componentType":5126,"count":21,"type":"SCALAR","min":[0],"max":[0.625]}},
    {{"bufferView":10,"componentType":5126,"count":21,"type":"VEC3"}}
  ],
  "meshes":[
    {{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":3,"WEIGHTS_0":4}},"indices":2}}]}},
    {{"primitives":[{{"attributes":{{"POSITION":6,"NORMAL":7}},"indices":8}}]}}
  ],
  "animations":[{{"name":"drink","samplers":[{{"input":9,"output":10,"interpolation":"STEP"}}],"channels":[{{"sampler":0,"target":{{"node":2,"path":"translation"}}}}]}}]
}}"#,
        bin.len(),
        bv_json.join(","),
        m_min[0],
        m_min[1],
        m_min[2],
        m_max[0],
        m_max[1],
        m_max[2],
        n_min[0],
        n_min[1],
        n_min[2],
        n_max[0],
        n_max[1],
        n_max[2],
    );
    fs::write(&glb, build_glb(&doc, &bin)).unwrap();

    let adv_str = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"drink","fps":32,"mesh_penetration":true,"config":{{"floor_y":0.0}}}}"#,
        esc_path(&glb)
    ));
    let adv = parse_result(&adv_str);
    assert_eq!(adv.get("status").as_str(), "fail");
    let pens = adv.get("mesh_penetrations").as_arr();
    assert!(!pens.is_empty(), "expected bottle neck penetration: {adv_str}");
    let p = &pens[0];
    assert_eq!(p.get("frame_ranges").as_str(), "8-14");
    assert!(p.get("pair").as_str().contains("MaskMesh") && p.get("pair").as_str().contains("BottleNeckProp"));
    assert!((p.get("max_depth_cm").as_f64() - 4.0).abs() <= 0.3, "expected ~4.0 cm depth, got {:?}", p);
    // Non-destructive advisory patch: push the bottle back out along the mask's front normal (+Z).
    let patch = adv
        .get("suggested_patches")
        .as_arr()
        .iter()
        .find(|p| p.get("issue") == &Val::Str("mesh_penetration".into()))
        .expect("missing mesh_penetration patch");
    assert_eq!(patch.get("move").as_str(), "BottleNeckProp");
    let esc = vec3(patch.get("escape_vector_cm"));
    assert!((esc[2] - 4.0).abs() <= 0.3 && esc[0].abs() < 0.2 && esc[1].abs() < 0.2, "escape {esc:?}");

    let gate_str = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"drink","fps":32,"output_mode":"gate","config":{{"floor_y":0.0}}}}"#,
        esc_path(&glb)
    ));
    assert_eq!(parse_result(&gate_str).get("status").as_str(), "FAIL");
}

/// Skinned closed `ArmorSkin` torso box + rigid `SwordProp` blade that stabs 5.0 cm into its front
/// face (z = +0.10) during frames 8..=14 of a 21-frame @32fps STEP clip named "stab".
fn armor_sword_glb(path: &Path) {
    let mut bin = Vec::new();
    let (ap, an, ai, a_min, a_max) = closed_box_data([-0.16, 1.00, -0.10], [0.16, 1.50, 0.10]);
    let mut aj = Vec::new();
    let mut aw = Vec::new();
    for _ in 0..8 {
        aj.extend_from_slice(&[0u16, 0, 0, 0]);
        aw.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
    }
    let ap_bv = push_f32(&mut bin, &ap);
    let an_bv = push_f32(&mut bin, &an);
    let ai_bv = push_u16(&mut bin, &ai);
    let aj_bv = push_u16(&mut bin, &aj);
    let aw_bv = push_f32(&mut bin, &aw);
    let ibm_bv = push_f32(&mut bin, &mat4_trans([0.0, -1.25, 0.0]));
    // 2x2x60 cm blade along +Z from its node origin; tip sits at z = 0.15 (5 cm in front of the armor).
    let (sp, sn, si, s_min, s_max) = closed_box_data([-0.01, -0.01, 0.0], [0.01, 0.01, 0.60]);
    let sp_bv = push_f32(&mut bin, &sp);
    let sn_bv = push_f32(&mut bin, &sn);
    let si_bv = push_u16(&mut bin, &si);
    let times: Vec<f32> = (0..=20).map(|f| f as f32 / 32.0).collect();
    let mut sword_t = Vec::with_capacity(21 * 3);
    for f in 0..=20 {
        let z = if (8..=14).contains(&f) { 0.05 } else { 0.15 };
        sword_t.extend_from_slice(&[0.0, 1.25, z]);
    }
    let t_bv = push_f32(&mut bin, &times);
    let st_bv = push_f32(&mut bin, &sword_t);
    let bvs = [ap_bv, an_bv, ai_bv, aj_bv, aw_bv, ibm_bv, sp_bv, sn_bv, si_bv, t_bv, st_bv];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
        .collect();
    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1,2]}}],
  "nodes":[
    {{"name":"mixamorig:Hips","translation":[0,1.25,0]}},
    {{"name":"ArmorSkin","mesh":0,"skin":0}},
    {{"name":"SwordProp","mesh":1,"translation":[0,1.25,0.15]}}
  ],
  "skins":[{{"joints":[0],"inverseBindMatrices":5}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":3,"componentType":5123,"count":8,"type":"VEC4"}},
    {{"bufferView":4,"componentType":5126,"count":8,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":1,"type":"MAT4"}},
    {{"bufferView":6,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":7,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":8,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":9,"componentType":5126,"count":21,"type":"SCALAR","min":[0],"max":[0.625]}},
    {{"bufferView":10,"componentType":5126,"count":21,"type":"VEC3"}}
  ],
  "meshes":[
    {{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":3,"WEIGHTS_0":4}},"indices":2}}]}},
    {{"primitives":[{{"attributes":{{"POSITION":6,"NORMAL":7}},"indices":8}}]}}
  ],
  "animations":[{{"name":"stab","samplers":[{{"input":9,"output":10,"interpolation":"STEP"}}],"channels":[{{"sampler":0,"target":{{"node":2,"path":"translation"}}}}]}}]
}}"#,
        bin.len(),
        bv_json.join(","),
        a_min[0], a_min[1], a_min[2], a_max[0], a_max[1], a_max[2],
        s_min[0], s_min[1], s_min[2], s_max[0], s_max[1], s_max[2],
    );
    fs::write(path, build_glb(&doc, &bin)).unwrap();
}

#[test]
fn scenario_c_bind_pose_cloth_exemption_and_single_mesh_self_penetration() {
    let tmp = TempDir::new("scen_c");

    // Part C1: Bind-pose tightly fitted shirt (same actor skinned shirt intersecting body 0.5cm already at bind pose) -> 0 false alarms
    let cloth_glb = tmp.path().join("cloth_fit.glb");
    {
        let mut bin = Vec::new();
        let (bp, bn, bi, b_min, b_max) = closed_box_data([-0.15, 0.80, -0.10], [0.15, 1.40, 0.10]);
        // Shirt overlaps body walls by 0.5cm at rest pose ([-0.145..0.155])
        let (sp, sn, si, s_min, s_max) = closed_box_data([-0.145, 0.82, -0.105], [0.155, 1.38, 0.105]);
        let mut j8 = Vec::new();
        let mut w8 = Vec::new();
        for _ in 0..8 {
            j8.extend_from_slice(&[0u16, 0, 0, 0]);
            w8.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
        }
        let bp_bv = push_f32(&mut bin, &bp);
        let bn_bv = push_f32(&mut bin, &bn);
        let bi_bv = push_u16(&mut bin, &bi);
        let sp_bv = push_f32(&mut bin, &sp);
        let sn_bv = push_f32(&mut bin, &sn);
        let si_bv = push_u16(&mut bin, &si);
        let j_bv = push_u16(&mut bin, &j8);
        let w_bv = push_f32(&mut bin, &w8);
        let ibm_bv = push_f32(&mut bin, &mat4_trans([0.0, -0.95, 0.0]));
        let times: Vec<f32> = (0..=15).map(|f| f as f32 / 30.0).collect();
        let mut hips_t = Vec::with_capacity(16 * 3);
        for f in 0..=15 {
            let s = (std::f32::consts::PI * (f as f32 / 15.0)).sin();
            hips_t.extend_from_slice(&[0.0, 0.95 + 0.03 * s * s, 0.0]);
        }
        let t_bv = push_f32(&mut bin, &times);
        let ht_bv = push_f32(&mut bin, &hips_t);
        let bvs = [
            bp_bv, bn_bv, bi_bv, sp_bv, sn_bv, si_bv, j_bv, w_bv, ibm_bv, t_bv, ht_bv,
        ];
        let bv_json: Vec<String> = bvs
            .iter()
            .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
            .collect();
        let doc = format!(
            r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1,2]}}],
  "nodes":[
    {{"name":"mixamorig:Hips","translation":[0,0.95,0]}},
    {{"name":"BodySkin","mesh":0,"skin":0}},
    {{"name":"ShirtSkin","mesh":1,"skin":0}}
  ],
  "skins":[{{"joints":[0],"inverseBindMatrices":8}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":3,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":4,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":5,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":6,"componentType":5123,"count":8,"type":"VEC4"}},
    {{"bufferView":7,"componentType":5126,"count":8,"type":"VEC4"}},
    {{"bufferView":8,"componentType":5126,"count":1,"type":"MAT4"}},
    {{"bufferView":9,"componentType":5126,"count":16,"type":"SCALAR","min":[0],"max":[0.5]}},
    {{"bufferView":10,"componentType":5126,"count":16,"type":"VEC3"}}
  ],
  "meshes":[
    {{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":6,"WEIGHTS_0":7}},"indices":2}}]}},
    {{"primitives":[{{"attributes":{{"POSITION":3,"NORMAL":4,"JOINTS_0":6,"WEIGHTS_0":7}},"indices":5}}]}}
  ],
  "animations":[{{"name":"idle","samplers":[{{"input":9,"output":10}}],"channels":[{{"sampler":0,"target":{{"node":0,"path":"translation"}}}}]}}]
}}"#,
            bin.len(),
            bv_json.join(","),
            b_min[0],
            b_min[1],
            b_min[2],
            b_max[0],
            b_max[1],
            b_max[2],
            s_min[0],
            s_min[1],
            s_min[2],
            s_max[0],
            s_max[1],
            s_max[2],
        );
        fs::write(&cloth_glb, build_glb(&doc, &bin)).unwrap();
    }

    let cloth_gate = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"idle","fps":30,"config":{{"floor_y":0.0}},"output_mode":"gate"}}"#,
        esc_path(&cloth_glb)
    ));
    assert_eq!(parse_result(&cloth_gate).get("status").as_str(), "PASS", "tight shirt false alarm: {cloth_gate}");

    // Part C2: Single unified mesh character whose RightHand part swings through Torso during frames 10..=18
    let self_glb = tmp.path().join("unified_self.glb");
    {
        let mut bin = Vec::new();
        // Single mesh containing Torso box (weighted to joint 0=Spine2) + RightHand box (weighted to joint 3=RightHand)
        let (tp, tn, ti, t_min, t_max) = closed_box_data([-0.16, 1.00, -0.10], [0.16, 1.55, 0.10]);
        let (hp, hn, hi, h_min, h_max) = closed_box_data([-0.30, 1.24, 0.14], [-0.18, 1.36, 0.24]);

        let mut all_p = tp;
        all_p.extend_from_slice(&hp);
        let mut all_n = tn;
        all_n.extend_from_slice(&hn);
        let mut all_i = ti;
        all_i.extend(hi.iter().map(|&idx| idx + 8));
        let mut all_j = Vec::with_capacity(16 * 4);
        let mut all_w = Vec::with_capacity(16 * 4);
        for v in 0..16 {
            let ji = if v < 8 { 0u16 } else { 3u16 };
            all_j.extend_from_slice(&[ji, 0, 0, 0]);
            all_w.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
        }

        let p_bv = push_f32(&mut bin, &all_p);
        let n_bv = push_f32(&mut bin, &all_n);
        let i_bv = push_u16(&mut bin, &all_i);
        let j_bv = push_u16(&mut bin, &all_j);
        let w_bv = push_f32(&mut bin, &all_w);
        let mut ibms = Vec::new();
        ibms.extend_from_slice(&mat4_trans([0.0, -1.25, 0.0]));     // 0 Spine2
        ibms.extend_from_slice(&mat4_trans([0.20, -1.30, 0.0]));    // 1 RightArm
        ibms.extend_from_slice(&mat4_trans([0.24, -1.30, -0.10]));  // 2 RightForeArm
        ibms.extend_from_slice(&mat4_trans([0.24, -1.30, -0.19]));  // 3 RightHand
        let ibm_bv = push_f32(&mut bin, &ibms);

        let times: Vec<f32> = (0..=25).map(|f| f as f32 / 32.0).collect();
        // Rotate RightForeArm around Y by -75 deg so RightHand (at local +0.09Z -> swings inward into -X, -Z) plunges inside Torso!
        let mut arm_r = Vec::with_capacity(26 * 4);
        for f in 0..=25 {
            let half = if (10..=18).contains(&f) {
                32.0f32.to_radians() // +64 deg inward around Y swings Z-forward hand into [-0.16..0.16, -0.10..0.10] Torso
            } else {
                0.0
            };
            arm_r.extend_from_slice(&[0.0, half.sin(), 0.0, half.cos()]);
        }
        let t_bv = push_f32(&mut bin, &times);
        let hr_bv = push_f32(&mut bin, &arm_r);

        let bvs = [p_bv, n_bv, i_bv, j_bv, w_bv, ibm_bv, t_bv, hr_bv];
        let bv_json: Vec<String> = bvs
            .iter()
            .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
            .collect();
        let doc = format!(
            r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,4]}}],
  "nodes":[
    {{"name":"mixamorig:Spine2","translation":[0,1.25,0],"children":[1]}},
    {{"name":"mixamorig:RightArm","translation":[-0.20,0.05,0],"children":[2]}},
    {{"name":"mixamorig:RightForeArm","translation":[-0.04,0.0,0.10],"children":[3]}},
    {{"name":"mixamorig:RightHand","translation":[0.0,0.0,0.09]}},
    {{"name":"UnifiedBody","mesh":0,"skin":0}}
  ],
  "skins":[{{"joints":[0,1,2,3],"inverseBindMatrices":5}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":16,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":16,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":72,"type":"SCALAR"}},
    {{"bufferView":3,"componentType":5123,"count":16,"type":"VEC4"}},
    {{"bufferView":4,"componentType":5126,"count":16,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":4,"type":"MAT4"}},
    {{"bufferView":6,"componentType":5126,"count":26,"type":"SCALAR","min":[0],"max":[0.78125]}},
    {{"bufferView":7,"componentType":5126,"count":26,"type":"VEC4"}}
  ],
  "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":3,"WEIGHTS_0":4}},"indices":2}}]}}],
  "animations":[{{"name":"punch_chest","samplers":[{{"input":6,"output":7,"interpolation":"STEP"}}],"channels":[{{"sampler":0,"target":{{"node":1,"path":"rotation"}}}}]}}]
}}"#,
            bin.len(),
            bv_json.join(","),
            t_min[0].min(h_min[0]),
            t_min[1].min(h_min[1]),
            t_min[2].min(h_min[2]),
            t_max[0].max(h_max[0]),
            t_max[1].max(h_max[1]),
            t_max[2].max(h_max[2]),
        );
        fs::write(&self_glb, build_glb(&doc, &bin)).unwrap();
    }

    let self_gate = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"punch_chest","fps":32,"config":{{"floor_y":0.0}},"output_mode":"gate","thresholds":{{"jitter_m_s2":{{"warn":50000,"fail":100000,"direction":"max"}}}}}}"#,
        esc_path(&self_glb)
    ));
    let sg = parse_result(&self_gate);
    assert_eq!(sg.get("status").as_str(), "FAIL", "unified self-penetration missed: {self_gate}");
    let sp = sg
        .get("failures")
        .as_arr()
        .iter()
        .find(|f| f.get("metric").as_str() == "mesh_penetration_cm")
        .expect("missing self mesh_penetration_cm");
    assert_eq!(sp.get("frames").as_str(), "10-18");
    assert!(sp.get("pair").as_str().contains("RightHand") && sp.get("pair").as_str().contains("Torso"));
    assert!(sp.get("max_val").as_f64() >= 2.0, "expected >= 2cm self penetration: {self_gate}");

    // Part C3: allow_self_penetration whitelists the intended RightHand<->Torso contact.
    let allowed_self = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"punch_chest","fps":32,"config":{{"floor_y":0.0}},"output_mode":"gate","mesh_penetration":{{"allow_self_penetration":[["RightHand","Torso"]]}},"thresholds":{{"jitter_m_s2":{{"warn":50000,"fail":100000,"direction":"max"}}}}}}"#,
        esc_path(&self_glb)
    ));
    assert!(
        failure(&parse_result(&allowed_self), "mesh_penetration_cm").is_none(),
        "allow_self_penetration ignored: {allowed_self}"
    );

    // Part C4: sword stabbing armor 5 cm. FAIL without override; exclude_pairs / allow_penetration -> PASS;
    // a frame-conditional exclude only hides the listed frames.
    let stab_glb = tmp.path().join("armor_sword.glb");
    armor_sword_glb(&stab_glb);
    let stab = |extra: &str| {
        run_json(&format!(
            r#"{{"op":"score","model":"{}","clip":"stab","fps":32,"config":{{"floor_y":0.0}},"output_mode":"gate"{extra},"thresholds":{{"jitter_m_s2":{{"warn":50000,"fail":100000,"direction":"max"}}}}}}"#,
            esc_path(&stab_glb)
        ))
    };
    let raw = stab("");
    let rg = parse_result(&raw);
    assert_eq!(rg.get("status").as_str(), "FAIL", "sword stab missed: {raw}");
    let rp = failure(&rg, "mesh_penetration_cm").expect("missing sword/armor penetration");
    assert!(rp.get("pair").as_str().contains("ArmorSkin") && rp.get("pair").as_str().contains("SwordProp"));
    assert_eq!(rp.get("frames").as_str(), "8-14");
    assert!((rp.get("max_val").as_f64() - 5.0).abs() <= 0.3, "{raw}");

    for extra in [
        r#","mesh_penetration":{"exclude_pairs":[["SwordProp","ArmorSkin"]]}"#,
        r#","allow_penetration":true"#,
    ] {
        let out = stab(extra);
        assert_eq!(parse_result(&out).get("status").as_str(), "PASS", "{extra}: {out}");
    }
    let partial = stab(r#","mesh_penetration":{"exclude_pairs":[{"pair":["SwordProp","ArmorSkin"],"frames":[8,11]}]}"#);
    let partial_g = parse_result(&partial);
    let pf = failure(&partial_g, "mesh_penetration_cm").expect("frame-conditional exclude hid too much");
    assert_eq!(pf.get("frames").as_str(), "12-14", "{partial}");
}

#[test]
fn scenario_d_grip_drift_surface_contact_vlm_crops_and_51f_perf() {
    let tmp = TempDir::new("scen_d");
    let glb = tmp.path().join("grip_51f.glb");

    let mut bin = Vec::new();
    // Skinned RightHand box around local origin [-0.04..0.04], world hand bone starts at [0.3, 1.0, 0.2]
    let (hp, hn, hi, h_min, h_max) = closed_box_data([-0.04, -0.04, -0.04], [0.04, 0.04, 0.04]);
    let mut hj = Vec::new();
    let mut hw = Vec::new();
    for _ in 0..8 {
        hj.extend_from_slice(&[0u16, 0, 0, 0]);
        hw.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
    }
    let hp_bv = push_f32(&mut bin, &hp);
    let hn_bv = push_f32(&mut bin, &hn);
    let hi_bv = push_u16(&mut bin, &hi);
    let hj_bv = push_u16(&mut bin, &hj);
    let hw_bv = push_f32(&mut bin, &hw);
    let ibm_bv = push_f32(&mut bin, &mat4_trans([0.0, 0.0, 0.0]));

    // Rigid PropCrate [x:-0.12..-0.04] at local origin -> touches RightHand right at x=-0.04 when prop sits at same pos!
    let (pp, pn, pi, p_min, p_max) = closed_box_data([-0.14, -0.06, -0.06], [-0.042, 0.06, 0.06]);
    let pp_bv = push_f32(&mut bin, &pp);
    let pn_bv = push_f32(&mut bin, &pn);
    let pi_bv = push_u16(&mut bin, &pi);

    // 51 frames (0..=50 @ 32fps for exact IEEE-754 STEP timestamps)
    let times: Vec<f32> = (0..=50).map(|f| f as f32 / 32.0).collect();
    let mut hand_t = Vec::with_capacity(51 * 3);
    let mut prop_t = Vec::with_capacity(51 * 3);
    let mut prop_r = Vec::with_capacity(51 * 4);
    for f in 0..=50 {
        let u = f as f32 / 50.0;
        let hx = 0.2 + 0.4 * u;
        let hy = 1.0 + 0.1 * (std::f32::consts::PI * u).sin();
        let hz = 0.1;
        hand_t.extend_from_slice(&[hx, hy, hz]);

        // During frames 20..=26 prop slips -0.035m along X (3.5 cm away from RightHand!) and twists 22 deg
        let slip = if (20..=26).contains(&f) { -0.035 } else { 0.0 };
        prop_t.extend_from_slice(&[hx + slip, hy, hz]);
        let half = if (20..=26).contains(&f) {
            11.0f32.to_radians() // 22 deg total twist
        } else {
            0.0
        };
        prop_r.extend_from_slice(&[0.0, half.sin(), 0.0, half.cos()]);
    }
    let t_bv = push_f32(&mut bin, &times);
    let ht_bv = push_f32(&mut bin, &hand_t);
    let pt_bv = push_f32(&mut bin, &prop_t);
    let pr_bv = push_f32(&mut bin, &prop_r);

    let bvs = [
        hp_bv, hn_bv, hi_bv, hj_bv, hw_bv, ibm_bv, pp_bv, pn_bv, pi_bv, t_bv, ht_bv, pt_bv, pr_bv,
    ];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
        .collect();

    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1,2]}}],
  "nodes":[
    {{"name":"mixamorig:RightHand","translation":[0.2,1.0,0.1]}},
    {{"name":"RightHandGeo","mesh":0,"skin":0}},
    {{"name":"PropCrate","mesh":1,"translation":[0.2,1.0,0.1],"children":[3]}},
    {{"name":"Crate_Grip_Socket","translation":[0,0,0]}}
  ],
  "skins":[{{"joints":[0],"inverseBindMatrices":5}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":3,"componentType":5123,"count":8,"type":"VEC4"}},
    {{"bufferView":4,"componentType":5126,"count":8,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":1,"type":"MAT4"}},
    {{"bufferView":6,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":7,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":8,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":9,"componentType":5126,"count":51,"type":"SCALAR","min":[0],"max":[1.5625]}},
    {{"bufferView":10,"componentType":5126,"count":51,"type":"VEC3"}},
    {{"bufferView":11,"componentType":5126,"count":51,"type":"VEC3"}},
    {{"bufferView":12,"componentType":5126,"count":51,"type":"VEC4"}}
  ],
  "meshes":[
    {{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":3,"WEIGHTS_0":4}},"indices":2}}]}},
    {{"primitives":[{{"attributes":{{"POSITION":6,"NORMAL":7}},"indices":8}}]}}
  ],
  "animations":[{{
    "name":"carry",
    "samplers":[
      {{"input":9,"output":10,"interpolation":"STEP"}},
      {{"input":9,"output":11,"interpolation":"STEP"}},
      {{"input":9,"output":12,"interpolation":"STEP"}}
    ],
    "channels":[
      {{"sampler":0,"target":{{"node":0,"path":"translation"}}}},
      {{"sampler":1,"target":{{"node":2,"path":"translation"}}}},
      {{"sampler":2,"target":{{"node":2,"path":"rotation"}}}}
    ]
  }}]
}}"#,
        bin.len(),
        bv_json.join(","),
        h_min[0],
        h_min[1],
        h_min[2],
        h_max[0],
        h_max[1],
        h_max[2],
        p_min[0],
        p_min[1],
        p_min[2],
        p_max[0],
        p_max[1],
        p_max[2],
    );
    fs::write(&glb, build_glb(&doc, &bin)).unwrap();
    let glb_before = fs::read(&glb).unwrap();

    // Advisory test with all 3 grip modes + 51f timing
    let t0 = Instant::now();
    let adv_str = run_json(&format!(
        r#"{{
          "op":"score","model":"{}","clip":"carry","fps":32,"config":{{"floor_y":0.0}},
          "grip_checks":[
            {{"id":"anchor_grip","hand_bone":"right_hand","prop":"PropCrate","prop_anchor":[0,0,0],"active_frames":[10,40],"max_distance_cm":1.5,"lock_initial_grip_rotation":true,"max_angle_deg":15.0}},
            {{"id":"socket_grip","hand_bone":"RightHand","prop_socket":"Crate_Grip_Socket","active_frames":[10,40],"max_distance_cm":1.5}},
            {{"id":"surf_grip","mode":"surface_contact","hand_bone":"right_hand","prop":"PropCrate","active_frames":[10,40],"max_gap_cm":1.5,"max_penetration_cm":0.5}}
          ]
        }}"#,
        esc_path(&glb)
    ));
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    eprintln!("51-frame single-pass score (BVH + 3 grip checks) elapsed: {elapsed_ms:.1} ms");
    let adv = parse_result(&adv_str);
    assert_eq!(adv.get("status").as_str(), "fail");
    let checks = adv.get("grip_checks").as_arr();
    assert_eq!(checks.len(), 3);
    assert_eq!(checks[0].get("frame_ranges").as_str(), "20-26");
    assert!((checks[0].get("max_drift_cm").as_f64() - 3.5).abs() <= 0.2);
    assert!((checks[0].get("max_angle_deg").as_f64() - 22.0).abs() <= 0.5);
    assert_eq!(checks[1].get("frame_ranges").as_str(), "20-26");
    assert!((checks[1].get("max_drift_cm").as_f64() - 3.5).abs() <= 0.2);
    assert_eq!(checks[2].get("frame_ranges").as_str(), "20-26");
    // Rotated 12cm-wide face brings the nearest corner closer than the 3.5 cm centre drift, still > 1.5 cm gap
    assert!(checks[2].get("max_drift_cm").as_f64() > 1.5);

    // Non-destructive suggested_patches: snap vector back onto the anchor and palm clearance delta.
    let patches = adv.get("suggested_patches").as_arr();
    let patch_for = |id: &str| {
        patches
            .iter()
            .find(|p| p.get("grip") == &Val::Str(id.into()))
            .unwrap_or_else(|| panic!("missing grip patch {id}: {adv_str}"))
    };
    let snap = vec3(patch_for("anchor_grip").get("snap_vector_cm"));
    assert!((snap[0] + 3.5).abs() <= 0.2 && snap[1].abs() < 0.2 && snap[2].abs() < 0.2, "snap {snap:?}");
    let palm = patch_for("surf_grip").get("palm_clearance_cm_delta").as_f64();
    assert!(palm < -1.5, "surface gap should ask to close palm clearance: {palm}");

    // Unified Gate + VLM Auto-Crop test
    let crop_dir = tmp.path().join("crops");
    let gate_crop_str = run_json(&format!(
        r#"{{
          "op":"score","model":"{}","clip":"carry","fps":32,"config":{{"floor_y":0.0}},
          "output_mode":"gate","max_issues":4,
          "render_anomaly_crops":true,"anomaly_crop_dir":"{}","anomaly_crop_limit":2,"anomaly_crop_size":160,
          "grip_checks":[
            {{"id":"anchor_grip","hand_bone":"right_hand","prop":"PropCrate","prop_anchor":[0,0,0],"active_frames":[10,40],"max_distance_cm":1.5,"lock_initial_grip_rotation":true,"max_angle_deg":15.0}}
          ]
        }}"#,
        esc_path(&glb),
        esc_path(&crop_dir)
    ));
    let gate_slice = result_slice(&gate_crop_str);
    assert!(
        gate_slice.len() <= 1800,
        "gate+crop output exceeded 1800 bytes ({}): {gate_slice}",
        gate_slice.len()
    );
    let gc = parse_result(&gate_crop_str);
    assert_eq!(gc.get("status").as_str(), "FAIL");
    let grip_fail = gc
        .get("failures")
        .as_arr()
        .iter()
        .find(|f| f.get("metric").as_str() == "grip_drift_cm")
        .expect("missing grip_drift_cm");
    assert_eq!(grip_fail.get("frames").as_str(), "20-26");
    assert!((grip_fail.get("max_val").as_f64() - 3.5).abs() <= 0.2);
    assert!(grip_fail.get("fix").get("snap_vector_cm") != &Val::Null, "gate hint missing: {gate_slice}");
    let crop_path = grip_fail.get("crop").as_str();
    assert!(Path::new(crop_path).is_file(), "VLM anomaly crop not written to disk: {crop_path}");
    assert!(fs::metadata(crop_path).unwrap().len() > 200);
    assert_eq!(fs::read(&glb).unwrap(), glb_before, "QA must never mutate the scene");

    // tool describe --json schema coverage for Stage 2 options
    let desc_out = Command::new(self::bin())
        .args(["tool", "describe", "--json"])
        .output()
        .unwrap();
    assert!(desc_out.status.success());
    let desc_s = String::from_utf8_lossy(&desc_out.stdout);
    for kw in [
        "\"unit_scale_to_cm\"",
        "\"mesh_penetration\"",
        "\"grip_checks\"",
        "\"surface_contact\"",
        "\"prop_socket\"",
        "\"lock_initial_grip_rotation\"",
        "\"render_anomaly_crops\"",
        "\"allow_penetration\"",
        "\"allow_self_penetration\"",
        "\"exclude_pairs\"",
        "\"escape_vector_cm\"",
        "\"palm_clearance_cm_delta\"",
    ] {
        assert!(desc_s.contains(kw), "tool describe --json missing Stage 2 schema option {kw}");
    }
}
