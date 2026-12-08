use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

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
    fn as_bool(&self) -> bool {
        match self {
            Val::Bool(b) => *b,
            _ => panic!("expected bool, got {self:?}"),
        }
    }
    fn as_str(&self) -> &str {
        match self {
            Val::Str(s) => s.as_str(),
            _ => panic!("expected str, got {self:?}"),
        }
    }
    fn as_arr(&self) -> &[Val] {
        match self {
            Val::Arr(a) => a,
            _ => panic!("expected array, got {self:?}"),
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
                loop {
                    self.ws();
                    if self.b[self.i] == b'}' {
                        self.i += 1;
                        return Val::Obj(m);
                    }
                    let k = self.str();
                    self.ws();
                    assert_eq!(self.b[self.i], b':');
                    self.i += 1;
                    let v = self.val();
                    m.insert(k, v);
                    self.ws();
                    if self.b[self.i] == b',' {
                        self.i += 1;
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                loop {
                    self.ws();
                    if self.b[self.i] == b']' {
                        self.i += 1;
                        return Val::Arr(a);
                    }
                    a.push(self.val());
                    self.ws();
                    if self.b[self.i] == b',' {
                        self.i += 1;
                    }
                }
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
                let n: f64 = std::str::from_utf8(&self.b[start..self.i])
                    .unwrap()
                    .parse()
                    .unwrap();
                Val::Num(n)
            }
        }
    }
}

fn parse_json(s: &str) -> Val {
    let mut p = Parser {
        b: s.as_bytes(),
        i: 0,
    };
    p.val()
}

fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() + 8) % 64 != 0 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (hv, add) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *hv = hv.wrapping_add(add);
        }
    }
    let mut out = [0u8; 32];
    for (i, w) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&w.to_be_bytes());
    }
    out
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("formframe_stage2_{name}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn box_geometry(
    cx: f32,
    cy: f32,
    cz: f32,
    hx: f32,
    hy: f32,
    hz: f32,
) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u32>) {
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        (
            [0., 0., 1.],
            [
                [cx - hx, cy - hy, cz + hz],
                [cx + hx, cy - hy, cz + hz],
                [cx + hx, cy + hy, cz + hz],
                [cx - hx, cy + hy, cz + hz],
            ],
        ),
        (
            [0., 0., -1.],
            [
                [cx + hx, cy - hy, cz - hz],
                [cx - hx, cy - hy, cz - hz],
                [cx - hx, cy + hy, cz - hz],
                [cx + hx, cy + hy, cz - hz],
            ],
        ),
        (
            [1., 0., 0.],
            [
                [cx + hx, cy - hy, cz + hz],
                [cx + hx, cy - hy, cz - hz],
                [cx + hx, cy + hy, cz - hz],
                [cx + hx, cy + hy, cz + hz],
            ],
        ),
        (
            [-1., 0., 0.],
            [
                [cx - hx, cy - hy, cz - hz],
                [cx - hx, cy - hy, cz + hz],
                [cx - hx, cy + hy, cz + hz],
                [cx - hx, cy + hy, cz - hz],
            ],
        ),
        (
            [0., 1., 0.],
            [
                [cx - hx, cy + hy, cz + hz],
                [cx + hx, cy + hy, cz + hz],
                [cx + hx, cy + hy, cz - hz],
                [cx - hx, cy + hy, cz - hz],
            ],
        ),
        (
            [0., -1., 0.],
            [
                [cx - hx, cy - hy, cz - hz],
                [cx + hx, cy - hy, cz - hz],
                [cx + hx, cy - hy, cz + hz],
                [cx - hx, cy - hy, cz + hz],
            ],
        ),
    ];
    let mut pos = Vec::new();
    let mut norm = Vec::new();
    let mut idx = Vec::new();
    for (n, corners) in faces {
        let base = pos.len() as u32;
        for c in corners {
            pos.push(c);
            norm.push(n);
        }
        idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (pos, norm, idx)
}

fn write_two_part_glb(path: &Path) {
    let (p0, n0, i0) = box_geometry(0.0, 0.2, 0.0, 0.22, 0.20, 0.22);
    let (p1, n1, i1) = box_geometry(0.0, 0.72, 0.0, 0.08, 0.34, 0.06);

    let append_part = |bin: &mut Vec<u8>, pos: &[[f32; 3]], norm: &[[f32; 3]], idx: &[u32]| {
        let mut min_p = [f32::INFINITY; 3];
        let mut max_p = [f32::NEG_INFINITY; 3];
        for p in pos {
            for k in 0..3 {
                min_p[k] = min_p[k].min(p[k]);
                max_p[k] = max_p[k].max(p[k]);
            }
        }
        let pos_off = bin.len();
        for p in pos {
            for &v in p {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
        let pos_len = bin.len() - pos_off;
        let norm_off = bin.len();
        for n in norm {
            for &v in n {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
        let norm_len = bin.len() - norm_off;
        let idx_off = bin.len();
        for &i in idx {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        let idx_len = bin.len() - idx_off;
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        (
            pos_off,
            pos_len,
            norm_off,
            norm_len,
            idx_off,
            idx_len,
            min_p,
            max_p,
            pos.len(),
            idx.len(),
        )
    };

    let mut bin = Vec::new();
    let a = append_part(&mut bin, &p0, &n0, &i0);
    let b = append_part(&mut bin, &p1, &n1, &i1);

    let json_str = format!(
        concat!(
            "{{",
            "\"asset\":{{\"version\":\"2.0\"}},",
            "\"scene\":0,",
            "\"scenes\":[{{\"nodes\":[0,1]}}],",
            "\"nodes\":[",
            "{{\"name\":\"guard_block\",\"mesh\":0}},",
            "{{\"name\":\"blade_shaft\",\"mesh\":1}}",
            "],",
            "\"meshes\":[",
            "{{\"name\":\"guard_block\",\"primitives\":[{{\"attributes\":{{\"POSITION\":0,\"NORMAL\":1}},\"indices\":2,\"material\":0}}]}},",
            "{{\"name\":\"blade_shaft\",\"primitives\":[{{\"attributes\":{{\"POSITION\":3,\"NORMAL\":4}},\"indices\":5,\"material\":1}}]}}",
            "],",
            "\"materials\":[",
            "{{\"name\":\"bronze\",\"pbrMetallicRoughness\":{{\"baseColorFactor\":[0.8,0.62,0.25,1.0],\"metallicFactor\":0.85,\"roughnessFactor\":0.3}}}},",
            "{{\"name\":\"steel\",\"pbrMetallicRoughness\":{{\"baseColorFactor\":[0.75,0.78,0.84,1.0],\"metallicFactor\":0.9,\"roughnessFactor\":0.25}}}}",
            "],",
            "\"buffers\":[{{\"byteLength\":{buf_len}}}],",
            "\"bufferViews\":[",
            "{{\"buffer\":0,\"byteOffset\":{a_po},\"byteLength\":{a_pl},\"target\":34962}},",
            "{{\"buffer\":0,\"byteOffset\":{a_no},\"byteLength\":{a_nl},\"target\":34962}},",
            "{{\"buffer\":0,\"byteOffset\":{a_io},\"byteLength\":{a_il},\"target\":34963}},",
            "{{\"buffer\":0,\"byteOffset\":{b_po},\"byteLength\":{b_pl},\"target\":34962}},",
            "{{\"buffer\":0,\"byteOffset\":{b_no},\"byteLength\":{b_nl},\"target\":34962}},",
            "{{\"buffer\":0,\"byteOffset\":{b_io},\"byteLength\":{b_il},\"target\":34963}}",
            "],",
            "\"accessors\":[",
            "{{\"bufferView\":0,\"componentType\":5126,\"count\":{a_vc},\"type\":\"VEC3\",\"min\":[{a_min0},{a_min1},{a_min2}],\"max\":[{a_max0},{a_max1},{a_max2}]}},",
            "{{\"bufferView\":1,\"componentType\":5126,\"count\":{a_vc},\"type\":\"VEC3\"}},",
            "{{\"bufferView\":2,\"componentType\":5125,\"count\":{a_ic},\"type\":\"SCALAR\"}},",
            "{{\"bufferView\":3,\"componentType\":5126,\"count\":{b_vc},\"type\":\"VEC3\",\"min\":[{b_min0},{b_min1},{b_min2}],\"max\":[{b_max0},{b_max1},{b_max2}]}},",
            "{{\"bufferView\":4,\"componentType\":5126,\"count\":{b_vc},\"type\":\"VEC3\"}},",
            "{{\"bufferView\":5,\"componentType\":5125,\"count\":{b_ic},\"type\":\"SCALAR\"}}",
            "]",
            "}}"
        ),
        buf_len = bin.len(),
        a_po = a.0,
        a_pl = a.1,
        a_no = a.2,
        a_nl = a.3,
        a_io = a.4,
        a_il = a.5,
        a_min0 = a.6[0],
        a_min1 = a.6[1],
        a_min2 = a.6[2],
        a_max0 = a.7[0],
        a_max1 = a.7[1],
        a_max2 = a.7[2],
        a_vc = a.8,
        a_ic = a.9,
        b_po = b.0,
        b_pl = b.1,
        b_no = b.2,
        b_nl = b.3,
        b_io = b.4,
        b_il = b.5,
        b_min0 = b.6[0],
        b_min1 = b.6[1],
        b_min2 = b.6[2],
        b_max0 = b.7[0],
        b_max1 = b.7[1],
        b_max2 = b.7[2],
        b_vc = b.8,
        b_ic = b.9,
    );
    let mut json_bytes = json_str.into_bytes();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E4942u32.to_le_bytes());
    glb.extend_from_slice(&bin);
    fs::write(path, glb).unwrap();
}

fn run_formframe(args: &[&str], stdin_json: Option<&str>, threads: Option<&str>) -> Val {
    let bin = env!("CARGO_BIN_EXE_formframe");
    let mut cmd = Command::new(bin);
    cmd.args(args);
    cmd.env("FORMFRAME_CPU_PCT", "100");
    if let Some(t) = threads {
        cmd.env("FORMFRAME_THREADS", t);
    }
    if stdin_json.is_some() {
        cmd.stdin(Stdio::piped());
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    if let Some(input) = stdin_json {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "formframe failed ({args:?}):\nstdout={stdout}\nstderr={stderr}"
    );
    parse_json(&stdout)
}

#[test]
fn mesh_polish_transitions_stage3_fail_to_pass() {
    let dir = temp_dir("polish_stage3");
    let raw_glb = dir.join("raw.glb");
    let polished_glb = dir.join("polished.glb");
    let sdf_glb = dir.join("sdf_fillet.glb");
    write_two_part_glb(&raw_glb);

    let raw_str = raw_glb.to_string_lossy().replace('\\', "/");
    let pol_str = polished_glb.to_string_lossy().replace('\\', "/");
    let sdf_str = sdf_glb.to_string_lossy().replace('\\', "/");

    let qa_before_req =
        format!(r#"{{"op":"mesh-qa","model":"{raw_str}","stage":3,"style":"hard_surface"}}"#);
    let qa_before = run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&qa_before_req),
        Some("1"),
    );
    let rb = qa_before.get("result");
    assert!(
        !rb.get("passed").as_bool(),
        "raw sharp mesh must FAIL Stage 3 mesh-qa: {rb:?}"
    );
    let razor_before = rb.get("edge_finish").get("razor_edge_ratio").as_f64();
    assert!(
        razor_before > 0.25,
        "expected high razor_edge_ratio before polish, got {razor_before}"
    );
    let failed_checks: Vec<&str> = rb
        .get("gate")
        .get("failed_checks")
        .as_arr()
        .iter()
        .map(|v| v.as_str())
        .collect();
    assert!(
        failed_checks.contains(&"RAZOR_EDGES"),
        "expected RAZOR_EDGES in failed_checks, got {failed_checks:?}"
    );

    let polish_req = format!(
        r#"{{
          "op": "mesh-polish",
          "model": "{raw_str}",
          "output": "{pol_str}",
          "mode": "edge_bevel",
          "angle_deg": 45.0,
          "bevel_radius": 0.015,
          "segments": 2,
          "part_rules": [
            {{ "match": "*guard*", "bevel_radius": 0.025, "segments": 2 }},
            {{ "match": "*blade*", "bevel_radius": 0.012, "segments": 2 }}
          ],
          "grooves": [
            {{ "kind": "plane_ring", "part": "*guard*", "point": [0, 0.20, 0], "normal": [0, 1, 0], "width": 0.03, "depth": 0.004, "profile": "v" }},
            {{ "kind": "collar_groove", "part": "*blade*", "center": [0, 0.72, 0], "axis": [0, 1, 0], "width": 0.03, "depth": 0.004, "profile": "u" }}
          ]
        }}"#
    );
    let pol_res = run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&polish_req),
        Some("2"),
    );
    let pr = pol_res.get("result");
    assert!(
        pr.get("watertight").as_bool(),
        "polished mesh must stay watertight: {pr:?}"
    );
    assert!(
        pr.get("grooves_applied").as_f64() >= 2.0,
        "expected both grooves applied, got {pr:?}"
    );
    let razor_after = pr.get("razor_edge_ratio_after").as_f64();
    assert!(
        razor_after < razor_before * 0.25 && razor_after <= 0.05,
        "razor_edge_ratio should drop dramatically ({razor_before} -> {razor_after})"
    );
    let qa_after_req =
        format!(r#"{{"op":"mesh-qa","model":"{pol_str}","stage":3,"style":"hard_surface"}}"#);
    let qa_after = run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&qa_after_req),
        Some("1"),
    );
    let ra = qa_after.get("result");
    assert_eq!(
        pr.get("shading_pinch_count").as_f64(),
        0.0,
        "pinches! pr={pr:?}\nsurface_flow={:?}",
        ra.get("surface_flow")
    );
    assert!(
        pr.get("sliver_face_ratio").as_f64() <= 0.03,
        "sliver_face_ratio too high: {pr:?}"
    );
    assert!(
        ra.get("passed").as_bool(),
        "polished mesh must PASS Stage 3 mesh-qa! result={ra:?}"
    );

    // Also verify sdf_fillet mode produces a valid watertight filleted GLB
    let sdf_req = format!(
        r#"{{"op":"mesh-polish","model":"{raw_str}","output":"{sdf_str}","mode":"sdf_fillet","bevel_radius":0.025,"sdf_resolution":36,"taubin_iters":3}}"#
    );
    let sdf_res = run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&sdf_req),
        Some("2"),
    );
    let sr = sdf_res.get("result");
    assert!(
        sr.get("watertight").as_bool(),
        "sdf_fillet must stay watertight: {sr:?}"
    );
    assert!(sr.get("faces_after").as_f64() > 100.0);
}

#[test]
fn bake_maps_curvature_cavity_edge_wear_deterministic_sha256() {
    let dir = temp_dir("bake_determinism");
    let raw_glb = dir.join("raw.glb");
    let high_glb = dir.join("high.glb");
    let low_glb = dir.join("low.glb");
    let bake_1t = dir.join("baked_1t.glb");
    let bake_4t = dir.join("baked_4t.glb");
    write_two_part_glb(&raw_glb);

    let raw_s = raw_glb.to_string_lossy().replace('\\', "/");
    let high_s = high_glb.to_string_lossy().replace('\\', "/");
    let low_s = low_glb.to_string_lossy().replace('\\', "/");

    run_formframe(
        &["submit", "--standalone", "--threads", "1", "--json", "-"],
        Some(&format!(
            r#"{{"op":"mesh-polish","model":"{raw_s}","output":"{high_s}","mode":"edge_bevel","bevel_radius":0.018,"segments":2}}"#
        )),
        Some("1"),
    );
    run_formframe(
        &["submit", "--standalone", "--threads", "1", "--json", "-"],
        Some(&format!(
            r#"{{"op":"retopo","model":"{high_s}","output":"{low_s}","mode":"skin_aware","ratio":0.85,"crease_angle_deg":55,"purify_slivers":true,"unwrap_uv":true}}"#
        )),
        Some("1"),
    );

    let run_bake = |out_path: &Path, threads: &str| {
        let out_s = out_path.to_string_lossy().replace('\\', "/");
        let req = format!(
            r#"{{
              "op": "bake-maps",
              "high": "{high_s}",
              "low": "{low_s}",
              "output": "{out_s}",
              "maps": ["base_color", "normal", "ao", "curvature", "cavity"],
              "size": 128,
              "pad_px": 2,
              "export_pngs": true,
              "edge_wear": {{
                "strength": 0.7,
                "roughness_delta": -0.2,
                "metallic_delta": 0.2,
                "highlight_tint": [0.95, 0.96, 1.0],
                "cavity_occlusion": 0.5
              }}
            }}"#
        );
        run_formframe(
            &[
                "submit",
                "--standalone",
                "--threads",
                threads,
                "--json",
                "-",
            ],
            Some(&req),
            Some(threads),
        )
    };

    let r1 = run_bake(&bake_1t, "1");
    let r4 = run_bake(&bake_4t, "4");
    assert!(r1.get("result").get("edge_wear_applied").as_bool());
    assert_eq!(
        r1.get("result").get("maps_baked"),
        r4.get("result").get("maps_baked")
    );

    // 1-thread vs 4-thread GLB bytes must be 100% SHA-256 identical
    let glb1 = fs::read(&bake_1t).unwrap();
    let glb4 = fs::read(&bake_4t).unwrap();
    assert_eq!(
        sha256_bytes(&glb1),
        sha256_bytes(&glb4),
        "baked GLB SHA-256 must match across 1 thread and 4 threads"
    );

    // Verify JSON chunk references metallicRoughnessTexture and curvature/cavity
    let jlen = u32::from_le_bytes(glb1[12..16].try_into().unwrap()) as usize;
    let gltf_json = std::str::from_utf8(&glb1[20..20 + jlen]).unwrap();
    assert!(
        gltf_json.contains("metallicRoughnessTexture"),
        "missing metallicRoughnessTexture in GLB"
    );
    assert!(
        gltf_json.contains("formframe_curvatureTexture"),
        "missing curvature metadata in GLB"
    );
    assert!(
        gltf_json.contains("formframe_cavityTexture"),
        "missing cavity metadata in GLB"
    );

    // All 6 PNGs must exist and match SHA-256 across 1 thread and 4 threads
    for map in [
        "base_color",
        "normal",
        "ao",
        "curvature",
        "cavity",
        "metallic_roughness",
    ] {
        let p1 = dir.join(format!("baked_1t_{map}.png"));
        let p4 = dir.join(format!("baked_4t_{map}.png"));
        let b1 = fs::read(&p1).unwrap_or_else(|e| panic!("missing {p1:?}: {e}"));
        let b4 = fs::read(&p4).unwrap_or_else(|e| panic!("missing {p4:?}: {e}"));
        assert_eq!(
            sha256_bytes(&b1),
            sha256_bytes(&b4),
            "baked PNG for map '{map}' differed between 1-thread and 4-thread runs"
        );
    }
}

#[test]
fn schema_has_40_ops_and_master_modeling_workflow() {
    let desc = run_formframe(&["tool", "describe", "--json"], None, None);
    let one_of = desc.get("oneOf").as_arr();
    assert_eq!(one_of.len(), 41, "expected 41 operations in schema oneOf");
    assert_ne!(
        desc.get("$defs").get("op_mesh-polish"),
        &Val::Null,
        "missing $defs.op_mesh-polish"
    );
    let wf = desc.get("x-workflows").get("master_modeling");
    assert_eq!(wf.get("stages").as_arr().len(), 5);
    assert_eq!(wf.get("anti_programmer_art_rules").as_arr().len(), 4);
}
