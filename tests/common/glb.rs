pub fn build_glb(doc_json: &str, bin_raw: &[u8]) -> Vec<u8> {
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

pub fn push_pad4(buf: &mut Vec<u8>) -> usize {
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
    buf.len()
}

pub fn push_f32(buf: &mut Vec<u8>, vals: &[f32]) -> (usize, usize) {
    let off = push_pad4(buf);
    for &v in vals {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    (off, vals.len() * 4)
}

pub fn push_u16(buf: &mut Vec<u8>, vals: &[u16]) -> (usize, usize) {
    let off = push_pad4(buf);
    for &v in vals {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    (off, vals.len() * 2)
}

pub fn mat4_trans(t: [f32; 3]) -> [f32; 16] {
    [
        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., t[0], t[1], t[2], 1.,
    ]
}

pub fn closed_box_data(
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

pub struct Gltf {
    pub bin: Vec<u8>,
    pub bvs: Vec<String>,
    pub accs: Vec<String>,
}

impl Gltf {
    pub fn view(&mut self, (o, l): (usize, usize)) -> usize {
        self.bvs.push(format!(
            r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#
        ));
        self.bvs.len() - 1
    }
    pub fn f32s(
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
    pub fn u16s(&mut self, v: &[u16], ty: &str, count: usize) -> usize {
        let bv = push_u16(&mut self.bin, v);
        let bv = self.view(bv);
        self.accs.push(format!(
            r#"{{"bufferView":{bv},"componentType":5123,"count":{count},"type":"{ty}"}}"#
        ));
        self.accs.len() - 1
    }
    pub fn mesh(&mut self, lo: [f32; 3], hi: [f32; 3], joint: Option<u16>) -> String {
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

pub fn qx(a: f32) -> [f32; 4] {
    [(a / 2.0).sin(), 0.0, 0.0, (a / 2.0).cos()]
}
pub fn qz(a: f32) -> [f32; 4] {
    [0.0, 0.0, (a / 2.0).sin(), (a / 2.0).cos()]
}

pub fn append_box_bone(
    verts: &mut Vec<[f32; 3]>,
    joints: &mut Vec<[u8; 4]>,
    weights: &mut Vec<[f32; 4]>,
    tris: &mut Vec<[u16; 3]>,
    lo: [f32; 3],
    hi: [f32; 3],
    joint_idx: u8,
) {
    let base = verts.len() as u16;
    let [x0, y0, z0] = lo;
    let [x1, y1, z1] = hi;
    let pts = [
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y0, z1],
        [x0, y0, z1],
        [x0, y1, z0],
        [x1, y1, z0],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    for p in pts {
        verts.push(p);
        joints.push([joint_idx, 0, 0, 0]);
        weights.push([1.0, 0.0, 0.0, 0.0]);
    }
    for [a, b, c] in [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ] {
        tris.push([base + a, base + b, base + c]);
    }
}
