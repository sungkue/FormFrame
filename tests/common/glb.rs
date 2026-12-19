#![allow(
    clippy::manual_is_multiple_of,
    clippy::type_complexity,
    clippy::chunks_exact_to_as_chunks
)]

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

pub struct PbrMat<'a> {
    pub name: &'a str,
    pub color: [f32; 3],
    pub metallic: f32,
    pub roughness: f32,
}

impl<'a> PbrMat<'a> {
    pub const fn new(name: &'a str, color: [f32; 3], metallic: f32, roughness: f32) -> Self {
        Self {
            name,
            color,
            metallic,
            roughness,
        }
    }
}

struct Part {
    mat_idx: usize,
    pos: Vec<f32>,
    nrm: Vec<f32>,
    idx: Vec<u16>,
    min: [f32; 3],
    max: [f32; 3],
}

pub struct SceneGlbBuilder {
    mats: Vec<(String, [f32; 3], f32, f32)>,
    parts: Vec<Part>,
}

impl SceneGlbBuilder {
    pub fn new() -> Self {
        Self {
            mats: Vec::new(),
            parts: Vec::new(),
        }
    }

    fn ensure_mat(&mut self, mat: &PbrMat<'_>) -> usize {
        if let Some(i) = self.mats.iter().position(|m| m.0 == mat.name) {
            return i;
        }
        self.mats
            .push((mat.name.to_string(), mat.color, mat.metallic, mat.roughness));
        self.mats.len() - 1
    }

    fn push_part(&mut self, mat: &PbrMat<'_>, pos: Vec<f32>, nrm: Vec<f32>, idx: Vec<u16>) {
        let mat_idx = self.ensure_mat(mat);
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in pos.chunks_exact(3) {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        self.parts.push(Part {
            mat_idx,
            pos,
            nrm,
            idx,
            min,
            max,
        });
    }

    /// Adds an axis-aligned closed box centered at `center` with full dimensions `size` (Y-up).
    pub fn add_box(&mut self, center: [f32; 3], size: [f32; 3], mat: &PbrMat<'_>) {
        let [cx, cy, cz] = center;
        let [hx, hy, hz] = [size[0] * 0.5, size[1] * 0.5, size[2] * 0.5];
        let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
            (
                [0., 0., -1.],
                [
                    [cx - hx, cy - hy, cz - hz],
                    [cx - hx, cy + hy, cz - hz],
                    [cx + hx, cy + hy, cz - hz],
                    [cx + hx, cy - hy, cz - hz],
                ],
            ),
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
                [0., -1., 0.],
                [
                    [cx - hx, cy - hy, cz - hz],
                    [cx + hx, cy - hy, cz - hz],
                    [cx + hx, cy - hy, cz + hz],
                    [cx - hx, cy - hy, cz + hz],
                ],
            ),
            (
                [0., 1., 0.],
                [
                    [cx - hx, cy + hy, cz - hz],
                    [cx - hx, cy + hy, cz + hz],
                    [cx + hx, cy + hy, cz + hz],
                    [cx + hx, cy + hy, cz - hz],
                ],
            ),
            (
                [1., 0., 0.],
                [
                    [cx + hx, cy - hy, cz - hz],
                    [cx + hx, cy + hy, cz - hz],
                    [cx + hx, cy + hy, cz + hz],
                    [cx + hx, cy - hy, cz + hz],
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
        ];
        let mut pos = Vec::with_capacity(24 * 3);
        let mut nrm = Vec::with_capacity(24 * 3);
        let mut idx = Vec::with_capacity(36);
        for (fi, (n, quad)) in faces.into_iter().enumerate() {
            let base = (fi * 4) as u16;
            for v in quad {
                pos.extend_from_slice(&v);
                nrm.extend_from_slice(&n);
            }
            idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        self.push_part(mat, pos, nrm, idx);
    }

    /// Adds a watertight UV sphere/ellipsoid centered at `center` with `radii` (Y-up).
    pub fn add_ellipsoid(
        &mut self,
        center: [f32; 3],
        radii: [f32; 3],
        stacks: usize,
        slices: usize,
        mat: &PbrMat<'_>,
    ) {
        let stacks = stacks.max(4);
        let slices = slices.max(6);
        let [cx, cy, cz] = center;
        let [rx, ry, rz] = radii;
        let mut pos = Vec::new();
        let mut nrm = Vec::new();
        let mut idx = Vec::new();

        let push_v = |pos: &mut Vec<f32>, nrm: &mut Vec<f32>, nx: f32, ny: f32, nz: f32| {
            pos.extend_from_slice(&[cx + rx * nx, cy + ry * ny, cz + rz * nz]);
            let inv_x = nx / rx.max(1e-6);
            let inv_y = ny / ry.max(1e-6);
            let inv_z = nz / rz.max(1e-6);
            let len = (inv_x * inv_x + inv_y * inv_y + inv_z * inv_z)
                .sqrt()
                .max(1e-6);
            nrm.extend_from_slice(&[inv_x / len, inv_y / len, inv_z / len]);
        };

        // Vertex 0: bottom pole (-Y)
        push_v(&mut pos, &mut nrm, 0.0, -1.0, 0.0);
        for i in 1..stacks {
            let phi = std::f32::consts::PI * (1.0 - i as f32 / stacks as f32);
            let sp = phi.sin();
            let cp = phi.cos();
            for j in 0..slices {
                let theta = std::f32::consts::TAU * (j as f32 / slices as f32);
                push_v(&mut pos, &mut nrm, sp * theta.cos(), cp, sp * theta.sin());
            }
        }
        let top_pole = (1 + (stacks - 1) * slices) as u16;
        push_v(&mut pos, &mut nrm, 0.0, 1.0, 0.0);

        // Bottom cap
        for j in 0..slices {
            let jn = (j + 1) % slices;
            idx.extend_from_slice(&[0, 1 + j as u16, 1 + jn as u16]);
        }
        // Middle bands
        for i in 0..(stacks - 2) {
            let r0 = 1 + i * slices;
            let r1 = 1 + (i + 1) * slices;
            for j in 0..slices {
                let jn = (j + 1) % slices;
                let p00 = (r0 + j) as u16;
                let p01 = (r0 + jn) as u16;
                let p10 = (r1 + j) as u16;
                let p11 = (r1 + jn) as u16;
                idx.extend_from_slice(&[p00, p10, p01, p10, p11, p01]);
            }
        }
        // Top cap
        let top_ring = 1 + (stacks - 2) * slices;
        for j in 0..slices {
            let jn = (j + 1) % slices;
            idx.extend_from_slice(&[top_pole, (top_ring + jn) as u16, (top_ring + j) as u16]);
        }
        self.push_part(mat, pos, nrm, idx);
    }

    pub fn add_sphere(
        &mut self,
        center: [f32; 3],
        radius: f32,
        stacks: usize,
        slices: usize,
        mat: &PbrMat<'_>,
    ) {
        self.add_ellipsoid(center, [radius, radius, radius], stacks, slices, mat);
    }

    /// Adds a closed cylinder upright along +Y centered at `center` with `radius` and `height`.
    pub fn add_cylinder(
        &mut self,
        center: [f32; 3],
        radius: f32,
        height: f32,
        slices: usize,
        mat: &PbrMat<'_>,
    ) {
        let slices = slices.max(6);
        let [cx, cy, cz] = center;
        let hy = height * 0.5;
        let mut pos = Vec::new();
        let mut nrm = Vec::new();
        let mut idx = Vec::new();

        // Bottom cap center (0) and ring (1..=slices)
        pos.extend_from_slice(&[cx, cy - hy, cz]);
        nrm.extend_from_slice(&[0.0, -1.0, 0.0]);
        for j in 0..slices {
            let th = std::f32::consts::TAU * (j as f32 / slices as f32);
            pos.extend_from_slice(&[cx + radius * th.cos(), cy - hy, cz + radius * th.sin()]);
            nrm.extend_from_slice(&[0.0, -1.0, 0.0]);
        }
        // Side bottom ring (1 + slices .. 1 + 2*slices) & side top ring (1 + 2*slices .. 1 + 3*slices)
        let sb = 1 + slices;
        let st = 1 + 2 * slices;
        for y_off in [-hy, hy] {
            for j in 0..slices {
                let th = std::f32::consts::TAU * (j as f32 / slices as f32);
                let (ct, st_f) = (th.cos(), th.sin());
                pos.extend_from_slice(&[cx + radius * ct, cy + y_off, cz + radius * st_f]);
                nrm.extend_from_slice(&[ct, 0.0, st_f]);
            }
        }
        // Top cap center & ring
        let tc = 1 + 3 * slices;
        let tr = tc + 1;
        pos.extend_from_slice(&[cx, cy + hy, cz]);
        nrm.extend_from_slice(&[0.0, 1.0, 0.0]);
        for j in 0..slices {
            let th = std::f32::consts::TAU * (j as f32 / slices as f32);
            pos.extend_from_slice(&[cx + radius * th.cos(), cy + hy, cz + radius * th.sin()]);
            nrm.extend_from_slice(&[0.0, 1.0, 0.0]);
        }

        for j in 0..slices {
            let jn = (j + 1) % slices;
            idx.extend_from_slice(&[0, (1 + j) as u16, (1 + jn) as u16]);
            idx.extend_from_slice(&[
                (sb + j) as u16,
                (st + j) as u16,
                (sb + jn) as u16,
                (st + j) as u16,
                (st + jn) as u16,
                (sb + jn) as u16,
            ]);
            idx.extend_from_slice(&[tc as u16, (tr + jn) as u16, (tr + j) as u16]);
        }
        self.push_part(mat, pos, nrm, idx);
    }

    pub fn build(&self) -> Vec<u8> {
        let mut g = Gltf {
            bin: Vec::new(),
            bvs: Vec::new(),
            accs: Vec::new(),
        };
        let mut prims = Vec::with_capacity(self.parts.len());
        for p in &self.parts {
            let vcount = p.pos.len() / 3;
            let pa = g.f32s(&p.pos, "VEC3", vcount, Some((p.min, p.max)));
            let na = g.f32s(&p.nrm, "VEC3", vcount, None);
            let ia = g.u16s(&p.idx, "SCALAR", p.idx.len());
            prims.push(format!(
                r#"{{"attributes":{{"POSITION":{pa},"NORMAL":{na}}},"indices":{ia},"material":{}}}"#,
                p.mat_idx
            ));
        }
        let mats_json: Vec<String> = self
            .mats
            .iter()
            .map(|(name, c, m, r)| {
                format!(
                    r#"{{"name":"{name}","pbrMetallicRoughness":{{"baseColorFactor":[{},{},{},1.0],"metallicFactor":{m},"roughnessFactor":{r}}}}}"#,
                    c[0], c[1], c[2]
                )
            })
            .collect();
        let doc = format!(
            r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],"meshes":[{{"primitives":[{}]}}],"materials":[{}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
            prims.join(","),
            mats_json.join(","),
            g.bin.len(),
            g.bvs.join(","),
            g.accs.join(",")
        );
        build_glb(&doc, &g.bin)
    }
}
