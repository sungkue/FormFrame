mod common;

use common::{
    TempDir, TestDaemon, esc_path,
    glb::{build_glb, mat4_trans, push_f32, push_pad4, push_u16},
    json::{Val, parse_json, result_slice},
    run_cli,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::Path,
};

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while !(padded.len() + 8).is_multiple_of(64) {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let (blocks, _) = padded.as_chunks::<64>();
    for block in blocks {
        let mut w = [0u32; 64];
        let (words, _) = block.as_slice().as_chunks::<4>();
        for (dst, chunk) in w[..16].iter_mut().zip(words) {
            *dst = u32::from_be_bytes(*chunk);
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
        for (&k, &wi) in SHA256_K.iter().zip(&w) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k)
                .wrapping_add(wi);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (dst, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *dst = dst.wrapping_add(delta);
        }
    }

    let mut out = String::with_capacity(64);
    for word in h {
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

fn file_sha256(path: &Path) -> String {
    let bytes = fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    sha256_hex(&bytes)
}

fn submit_on_daemon(daemon: &TestDaemon, job: &str, cwd: Option<&Path>) -> (String, Val, u32) {
    let out = daemon.submit(job, cwd);
    let stdout = String::from_utf8(out.stdout).expect("utf8 stdout");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(0),
        "daemon job failed:\nstdout={stdout}\nstderr={stderr}\njob={job}"
    );
    let parsed = parse_json(&stdout);
    assert_eq!(
        parsed.get("error"),
        &Val::Null,
        "unexpected daemon error: {parsed:?}"
    );
    let pid = parsed.get("metrics").get("server_pid").as_f64() as u32;
    (stdout, parsed, pid)
}

fn run_cli_ok(args: &[&str], stdin: Option<&str>, cwd: Option<&Path>) -> String {
    let out = run_cli(args, stdin, cwd);
    let stdout = String::from_utf8(out.stdout).expect("utf8 stdout");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(0),
        "cli failed for {args:?}:\nstdout={stdout}\nstderr={stderr}"
    );
    stdout
}

struct RoundedBoxSpec {
    name: &'static str,
    center: [f64; 3],
    half_outer: f64,
    core: f64,
    radius: f64,
    subdiv: usize,
    base_color: [f32; 3],
    metallic: f32,
    roughness: f32,
}

struct RoundedBoxMesh {
    pos: Vec<f32>,
    norm: Vec<f32>,
    idx: Vec<u32>,
    min_p: [f32; 3],
    max_p: [f32; 3],
}

fn build_rounded_box_mesh(spec: &RoundedBoxSpec) -> RoundedBoxMesh {
    let n = spec.subdiv;
    let [cx, cy, cz] = spec.center;
    let mut vert_map: BTreeMap<[i32; 3], u32> = BTreeMap::new();
    let mut pos = Vec::new();
    let mut norm = Vec::new();

    let mut add_vert = |grid: [f64; 3], face_n: [f64; 3]| -> u32 {
        let key = [
            (grid[0] * 10_000.0).round() as i32,
            (grid[1] * 10_000.0).round() as i32,
            (grid[2] * 10_000.0).round() as i32,
        ];
        if let Some(&id) = vert_map.get(&key) {
            return id;
        }
        let q = [
            grid[0] * spec.half_outer,
            grid[1] * spec.half_outer,
            grid[2] * spec.half_outer,
        ];
        let c = [
            q[0].clamp(-spec.core, spec.core),
            q[1].clamp(-spec.core, spec.core),
            q[2].clamp(-spec.core, spec.core),
        ];
        let d = [q[0] - c[0], q[1] - c[1], q[2] - c[2]];
        let dl = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let (p, nv) = if dl > 1e-8 {
            let un = [d[0] / dl, d[1] / dl, d[2] / dl];
            (
                [
                    cx + c[0] + un[0] * spec.radius,
                    cy + c[1] + un[1] * spec.radius,
                    cz + c[2] + un[2] * spec.radius,
                ],
                un,
            )
        } else {
            ([cx + q[0], cy + q[1], cz + q[2]], face_n)
        };
        let id = (pos.len() / 3) as u32;
        pos.extend_from_slice(&[p[0] as f32, p[1] as f32, p[2] as f32]);
        norm.extend_from_slice(&[nv[0] as f32, nv[1] as f32, nv[2] as f32]);
        vert_map.insert(key, id);
        id
    };

    let mut idx = Vec::new();
    let face_defs: [([f64; 3], [f64; 3], [f64; 3]); 6] = [
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    ];
    for (fn_v, u_ax, v_ax) in face_defs {
        let mut grid_ids = vec![vec![0u32; n + 1]; n + 1];
        for (j, row) in grid_ids.iter_mut().enumerate() {
            let tv = -1.0 + 2.0 * (j as f64 / n as f64);
            for (i, cell) in row.iter_mut().enumerate() {
                let tu = -1.0 + 2.0 * (i as f64 / n as f64);
                let g = [
                    fn_v[0] + u_ax[0] * tu + v_ax[0] * tv,
                    fn_v[1] + u_ax[1] * tu + v_ax[1] * tv,
                    fn_v[2] + u_ax[2] * tu + v_ax[2] * tv,
                ];
                *cell = add_vert(g, fn_v);
            }
        }
        for j in 0..n {
            for i in 0..n {
                let v00 = grid_ids[j][i];
                let v10 = grid_ids[j][i + 1];
                let v11 = grid_ids[j + 1][i + 1];
                let v01 = grid_ids[j + 1][i];
                idx.extend_from_slice(&[v00, v10, v11, v00, v11, v01]);
            }
        }
    }

    let mut min_p = [f32::INFINITY; 3];
    let mut max_p = [f32::NEG_INFINITY; 3];
    let (pts, _) = pos.as_chunks::<3>();
    for p in pts {
        for ((lo, hi), &v) in min_p.iter_mut().zip(max_p.iter_mut()).zip(p) {
            *lo = lo.min(v);
            *hi = hi.max(v);
        }
    }
    RoundedBoxMesh {
        pos,
        norm,
        idx,
        min_p,
        max_p,
    }
}

fn push_u32(buf: &mut Vec<u8>, vals: &[u32]) -> (usize, usize) {
    let off = push_pad4(buf);
    for &v in vals {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    (off, vals.len() * 4)
}

fn write_two_part_beveled_glb(path: &Path) {
    let specs = [
        RoundedBoxSpec {
            name: "beveled_base",
            center: [0.0, 0.36, 0.0],
            half_outer: 0.36,
            core: 0.25,
            radius: 0.11,
            subdiv: 8,
            base_color: [0.64, 0.68, 0.74],
            metallic: 0.65,
            roughness: 0.34,
        },
        RoundedBoxSpec {
            name: "beveled_cap",
            center: [0.0, 0.84, 0.0],
            half_outer: 0.20,
            core: 0.12,
            radius: 0.08,
            subdiv: 4,
            base_color: [0.78, 0.48, 0.34],
            metallic: 0.10,
            roughness: 0.58,
        },
    ];

    let mut bin = Vec::new();
    let mut bvs = Vec::new();
    let mut accs = Vec::new();
    let mut mats = Vec::new();
    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    let mut root_nodes = Vec::new();

    for (idx_i, spec) in specs.iter().enumerate() {
        let mesh = build_rounded_box_mesh(spec);
        let vcount = mesh.pos.len() / 3;
        let (po, pl) = push_f32(&mut bin, &mesh.pos);
        let (no, nl) = push_f32(&mut bin, &mesh.norm);
        let (io, il) = push_u32(&mut bin, &mesh.idx);

        let bv_p = bvs.len();
        bvs.push(format!(
            r#"{{"buffer":0,"byteOffset":{po},"byteLength":{pl},"target":34962}}"#
        ));
        let bv_n = bvs.len();
        bvs.push(format!(
            r#"{{"buffer":0,"byteOffset":{no},"byteLength":{nl},"target":34962}}"#
        ));
        let bv_i = bvs.len();
        bvs.push(format!(
            r#"{{"buffer":0,"byteOffset":{io},"byteLength":{il},"target":34963}}"#
        ));

        let acc_p = accs.len();
        accs.push(format!(
            r#"{{"bufferView":{bv_p},"componentType":5126,"count":{vcount},"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}}"#,
            mesh.min_p[0], mesh.min_p[1], mesh.min_p[2], mesh.max_p[0], mesh.max_p[1], mesh.max_p[2]
        ));
        let acc_n = accs.len();
        accs.push(format!(
            r#"{{"bufferView":{bv_n},"componentType":5126,"count":{vcount},"type":"VEC3"}}"#
        ));
        let acc_i = accs.len();
        accs.push(format!(
            r#"{{"bufferView":{bv_i},"componentType":5125,"count":{},"type":"SCALAR"}}"#,
            mesh.idx.len()
        ));

        mats.push(format!(
            r#"{{"name":"{}_mat","pbrMetallicRoughness":{{"baseColorFactor":[{},{},{},1.0],"metallicFactor":{},"roughnessFactor":{}}}}}"#,
            spec.name, spec.base_color[0], spec.base_color[1], spec.base_color[2], spec.metallic, spec.roughness
        ));
        meshes.push(format!(
            r#"{{"name":"{}","primitives":[{{"attributes":{{"POSITION":{acc_p},"NORMAL":{acc_n}}},"indices":{acc_i},"material":{idx_i}}}]}}"#,
            spec.name
        ));
        nodes.push(format!(r#"{{"name":"{}","mesh":{idx_i}}}"#, spec.name));
        root_nodes.push(idx_i.to_string());
    }

    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[{}]}}],"nodes":[{}],"meshes":[{}],"materials":[{}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        root_nodes.join(","),
        nodes.join(","),
        meshes.join(","),
        mats.join(","),
        bin.len(),
        bvs.join(","),
        accs.join(",")
    );
    fs::write(path, build_glb(&doc, &bin)).expect("write beveled glb");
}

struct BoxBufferViews {
    pos: (usize, usize),
    nrm: (usize, usize),
    uv: (usize, usize),
    idx: (usize, usize),
    min_p: [f32; 3],
    max_p: [f32; 3],
}

fn append_skinned_box_mesh(bin: &mut Vec<u8>, size: [f32; 3], center: [f32; 3]) -> BoxBufferViews {
    let [hx, hy, hz] = [size[0] * 0.5, size[1] * 0.5, size[2] * 0.5];
    let [cx, cy, cz] = center;
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        (
            [0.0, 0.0, 1.0],
            [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]],
        ),
        (
            [0.0, 0.0, -1.0],
            [
                [hx, -hy, -hz],
                [-hx, -hy, -hz],
                [-hx, hy, -hz],
                [hx, hy, -hz],
            ],
        ),
        (
            [1.0, 0.0, 0.0],
            [[hx, -hy, hz], [hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz]],
        ),
        (
            [-1.0, 0.0, 0.0],
            [
                [-hx, -hy, -hz],
                [-hx, -hy, hz],
                [-hx, hy, hz],
                [-hx, hy, -hz],
            ],
        ),
        (
            [0.0, 1.0, 0.0],
            [[-hx, hy, hz], [hx, hy, hz], [hx, hy, -hz], [-hx, hy, -hz]],
        ),
        (
            [0.0, -1.0, 0.0],
            [
                [-hx, -hy, -hz],
                [hx, -hy, -hz],
                [hx, -hy, hz],
                [-hx, -hy, hz],
            ],
        ),
    ];

    let mut pos = Vec::with_capacity(24 * 3);
    let mut nrm = Vec::with_capacity(24 * 3);
    let mut uv = Vec::with_capacity(24 * 2);
    let mut idx = Vec::with_capacity(36);
    for (fi, (n, corners)) in faces.iter().enumerate() {
        let base = (fi * 4) as u16;
        for (ci, c) in corners.iter().enumerate() {
            pos.extend_from_slice(&[cx + c[0], cy + c[1], cz + c[2]]);
            nrm.extend_from_slice(n);
            let u = if ci == 1 || ci == 2 { 1.0 } else { 0.0 };
            let v = if ci >= 2 { 1.0 } else { 0.0 };
            uv.extend_from_slice(&[u, v]);
        }
        idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    BoxBufferViews {
        pos: push_f32(bin, &pos),
        nrm: push_f32(bin, &nrm),
        uv: push_f32(bin, &uv),
        idx: push_u16(bin, &idx),
        min_p: [cx - hx, cy - hy, cz - hz],
        max_p: [cx + hx, cy + hy, cz + hz],
    }
}

fn write_stretch_skinned_glb(path: &Path) {
    let mut bin = Vec::new();
    let mesh_bvs = append_skinned_box_mesh(&mut bin, [0.2, 0.8, 0.15], [0.0, 0.8, 0.0]);
    let mut jnts = Vec::with_capacity(24 * 4);
    let mut wgts = Vec::with_capacity(24 * 4);
    for _ in 0..24 {
        jnts.extend_from_slice(&[0u16, 0, 0, 0]);
        wgts.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
    }
    let j_bv = push_u16(&mut bin, &jnts);
    let w_bv = push_f32(&mut bin, &wgts);
    let mut ibms = Vec::with_capacity(32);
    ibms.extend_from_slice(&mat4_trans([0.0, -0.95, 0.0]));
    ibms.extend_from_slice(&mat4_trans([0.0, -1.20, 0.0]));
    let ibm_bv = push_f32(&mut bin, &ibms);
    let times: Vec<f32> = (0..=25).map(|f| f as f32 / 30.0).collect();
    let mut spine_t = Vec::with_capacity(26 * 3);
    for f in 0..=25 {
        let stretch = if (10..=15).contains(&f) || f == 20 {
            0.32
        } else {
            0.0
        };
        spine_t.extend_from_slice(&[0.0, 0.25 + stretch, 0.0]);
    }
    let t_bv = push_f32(&mut bin, &times);
    let st_bv = push_f32(&mut bin, &spine_t);
    let bvs = [
        mesh_bvs.pos,
        mesh_bvs.nrm,
        mesh_bvs.uv,
        mesh_bvs.idx,
        j_bv,
        w_bv,
        ibm_bv,
        t_bv,
        st_bv,
    ];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(off, len)| format!(r#"{{"buffer":0,"byteOffset":{off},"byteLength":{len}}}"#))
        .collect();
    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,2]}}],
  "nodes":[
    {{"name":"mixamorig:Hips","translation":[0,0.95,0],"children":[1]}},
    {{"name":"mixamorig:Spine","translation":[0,0.25,0]}},
    {{"name":"Body","mesh":0,"skin":0}}
  ],
  "skins":[{{"joints":[0,1],"inverseBindMatrices":6}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":24,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":24,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5126,"count":24,"type":"VEC2"}},
    {{"bufferView":3,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":4,"componentType":5123,"count":24,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":24,"type":"VEC4"}},
    {{"bufferView":6,"componentType":5126,"count":2,"type":"MAT4"}},
    {{"bufferView":7,"componentType":5126,"count":26,"type":"SCALAR","min":[0],"max":[0.833334]}},
    {{"bufferView":8,"componentType":5126,"count":26,"type":"VEC3"}}
  ],
  "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2,"JOINTS_0":4,"WEIGHTS_0":5}},"indices":3}}]}}],
  "animations":[{{"name":"stretch","samplers":[{{"input":7,"output":8}}],"channels":[{{"sampler":0,"target":{{"node":1,"path":"translation"}}}}]}}]
}}"#,
        bin.len(),
        bv_json.join(","),
        mesh_bvs.min_p[0],
        mesh_bvs.min_p[1],
        mesh_bvs.min_p[2],
        mesh_bvs.max_p[0],
        mesh_bvs.max_p[1],
        mesh_bvs.max_p[2],
    );
    fs::write(path, build_glb(&doc, &bin)).expect("write stretch skinned glb");
}

#[test]
fn p0_cpu_determinism_1_thread_vs_multithread_sha256() {
    let tmp = TempDir::new("p0_det");
    let fixture = tmp.path().join("two_part_beveled.glb");
    write_two_part_beveled_glb(&fixture);

    let d1_dir = tmp.path().join("d1");
    let d4_dir = tmp.path().join("d4");
    fs::create_dir_all(&d1_dir).expect("create d1 dir");
    fs::create_dir_all(&d4_dir).expect("create d4 dir");

    let d1 = TestDaemon::start(Some(1));
    let d4 = TestDaemon::start(Some(4));

    // (1) shot default PBR
    let pbr_d1 = d1_dir.join("pbr.png");
    let pbr_d4 = d4_dir.join("pbr.png");
    let pbr_job = |out: &Path| {
        format!(
            r#"{{"op":"shot","model":"{}","renderer":"cpu","quality":"balanced","frame":0,"width":128,"height":128,"output":"{}"}}"#,
            esc_path(&fixture),
            esc_path(out)
        )
    };
    let (_, _, pid1) = submit_on_daemon(&d1, &pbr_job(&pbr_d1), None);
    let (_, _, pid4) = submit_on_daemon(&d4, &pbr_job(&pbr_d4), None);
    assert_ne!(
        pid1, pid4,
        "isolated 1-thread and 4-thread daemons must have distinct server_pid"
    );
    assert_eq!(
        file_sha256(&pbr_d1),
        file_sha256(&pbr_d4),
        "default PBR shot PNG SHA-256 mismatch (1t vs 4t)"
    );

    // (2) shot NPR ink_wash_drama
    let npr_d1 = d1_dir.join("npr.png");
    let npr_d4 = d4_dir.join("npr.png");
    let npr_job = |out: &Path| {
        format!(
            r#"{{"op":"shot","model":"{}","renderer":"cpu","look_preset":"ink_wash_drama","frame":0,"width":128,"height":128,"output":"{}"}}"#,
            esc_path(&fixture),
            esc_path(out)
        )
    };
    submit_on_daemon(&d1, &npr_job(&npr_d1), None);
    submit_on_daemon(&d4, &npr_job(&npr_d4), None);
    assert_eq!(
        file_sha256(&npr_d1),
        file_sha256(&npr_d4),
        "ink_wash_drama shot PNG SHA-256 mismatch (1t vs 4t)"
    );

    // (3) shot diagnostic passes [rgb, zebra, curvature]
    let diag_d1 = d1_dir.join("diag.png");
    let diag_d4 = d4_dir.join("diag.png");
    let diag_job = |out: &Path| {
        format!(
            r#"{{"op":"shot","model":"{}","renderer":"cpu","look_preset":"modeling_catchlight","passes":["rgb","zebra","curvature"],"frame":0,"width":128,"height":128,"output":"{}"}}"#,
            esc_path(&fixture),
            esc_path(out)
        )
    };
    let (_, diag_v1, _) = submit_on_daemon(&d1, &diag_job(&diag_d1), None);
    let (_, diag_v4, _) = submit_on_daemon(&d4, &diag_job(&diag_d4), None);
    let outs1 = diag_v1.get("result").get("outputs").as_arr();
    let outs4 = diag_v4.get("result").get("outputs").as_arr();
    assert_eq!(outs1.len(), 3, "expected 3 diagnostic pass outputs (d1)");
    assert_eq!(outs4.len(), 3, "expected 3 diagnostic pass outputs (d4)");
    for (idx, (p1, p4)) in outs1.iter().zip(outs4.iter()).enumerate() {
        assert_eq!(
            file_sha256(Path::new(p1.as_str())),
            file_sha256(Path::new(p4.as_str())),
            "diagnostic pass {idx} PNG SHA-256 mismatch (1t vs 4t)"
        );
    }

    // (4) retopo
    let retopo_d1 = d1_dir.join("retopo.glb");
    let retopo_d4 = d4_dir.join("retopo.glb");
    let retopo_job = |out: &Path| {
        format!(
            r#"{{"op":"retopo","model":"{}","mode":"skin_aware","ratio":0.75,"crease_angle_deg":45.0,"purify_slivers":true,"unwrap_uv":true,"output":"{}"}}"#,
            esc_path(&fixture),
            esc_path(out)
        )
    };
    submit_on_daemon(&d1, &retopo_job(&retopo_d1), None);
    submit_on_daemon(&d4, &retopo_job(&retopo_d4), None);
    assert_eq!(
        file_sha256(&retopo_d1),
        file_sha256(&retopo_d4),
        "retopo GLB SHA-256 mismatch (1t vs 4t)"
    );

    // (5) bake-maps (GLB + 6 exported PNGs)
    let bake_d1 = d1_dir.join("baked.glb");
    let bake_d4 = d4_dir.join("baked.glb");
    let bake_job = |low: &Path, out: &Path| {
        format!(
            r#"{{"op":"bake-maps","high":"{}","low":"{}","maps":["base_color","normal","ao","curvature","cavity"],"size":64,"pad_px":2,"export_pngs":true,"edge_wear":{{"strength":0.6,"roughness_delta":-0.15,"metallic_delta":0.15,"highlight_tint":[0.95,0.96,1.0],"cavity_occlusion":0.4}},"output":"{}"}}"#,
            esc_path(&fixture),
            esc_path(low),
            esc_path(out)
        )
    };
    let (_, bake_v1, _) = submit_on_daemon(&d1, &bake_job(&retopo_d1, &bake_d1), None);
    let (_, bake_v4, _) = submit_on_daemon(&d4, &bake_job(&retopo_d4, &bake_d4), None);
    assert_eq!(
        file_sha256(&bake_d1),
        file_sha256(&bake_d4),
        "bake-maps GLB SHA-256 mismatch (1t vs 4t)"
    );
    let pngs1 = bake_v1.get("result").get("png_outputs").as_arr();
    let pngs4 = bake_v4.get("result").get("png_outputs").as_arr();
    assert_eq!(pngs1.len(), 6, "expected 6 baked PNG outputs (d1)");
    assert_eq!(pngs4.len(), 6, "expected 6 baked PNG outputs (d4)");
    for map_name in [
        "base_color",
        "normal",
        "ao",
        "curvature",
        "cavity",
        "metallic_roughness",
    ] {
        let p1 = d1_dir.join(format!("baked_{map_name}.png"));
        let p4 = d4_dir.join(format!("baked_{map_name}.png"));
        assert!(p1.is_file(), "missing baked PNG: {}", p1.display());
        assert!(p4.is_file(), "missing baked PNG: {}", p4.display());
        assert_eq!(
            file_sha256(&p1),
            file_sha256(&p4),
            "bake-maps {map_name} PNG SHA-256 mismatch (1t vs 4t)"
        );
    }
}

#[test]
fn p0_qa_closed_loop_contracts_and_compact_inspect() {
    let tmp = TempDir::new("p0_qa_contracts");

    // 1. score (bone-stretch failure, read-only input, gate size <= 1800)
    let stretch_glb = tmp.path().join("stretch.glb");
    write_stretch_skinned_glb(&stretch_glb);
    let stretch_sha = file_sha256(&stretch_glb);

    let score_norm_out = run_cli_ok(
        &["submit", "--standalone", "--json", "-"],
        Some(&format!(
            r#"{{"op":"score","model":"{}","clip":"stretch","fps":30}}"#,
            esc_path(&stretch_glb)
        )),
        None,
    );
    let score_norm = parse_json(&score_norm_out);
    assert_eq!(score_norm.get("result").get("status").as_str(), "fail");
    assert_eq!(
        file_sha256(&stretch_glb),
        stretch_sha,
        "score mutated input"
    );

    let score_gate_out = run_cli_ok(
        &["submit", "--standalone", "--json", "-"],
        Some(&format!(
            r#"{{"op":"score","model":"{}","clip":"stretch","fps":30,"output_mode":"gate"}}"#,
            esc_path(&stretch_glb)
        )),
        None,
    );
    assert!(
        result_slice(&score_gate_out).len() <= 1800,
        "score gate result exceeded 1800 bytes: {}",
        result_slice(&score_gate_out).len()
    );
    assert!(
        score_gate_out.trim().len() <= 1800,
        "score gate stdout exceeded 1800 bytes: {}",
        score_gate_out.trim().len()
    );
    let score_gate = parse_json(&score_gate_out);
    assert_eq!(score_gate.get("result").get("status").as_str(), "FAIL");
    assert!(
        !score_gate.get("result").get("failures").as_arr().is_empty(),
        "score gate must report non-empty failures"
    );
    assert_eq!(
        file_sha256(&stretch_glb),
        stretch_sha,
        "score gate mutated input"
    );

    // 2. mesh-qa (sharp un-beveled box fails stage 3, read-only input)
    let box_glb = tmp.path().join("sharp_box.glb");
    {
        let mut b = common::glb::SceneGlbBuilder::new();
        b.add_box(
            [0.0, 0.5, 0.0],
            [1.0, 1.0, 1.0],
            &common::glb::PbrMat::new("box", [0.7, 0.7, 0.7], 0.0, 0.5),
        );
        fs::write(&box_glb, b.build()).expect("write sharp box glb");
    }
    let box_sha = file_sha256(&box_glb);

    let mqa_norm_out = run_cli_ok(
        &["submit", "--standalone", "--json", "-"],
        Some(&format!(
            r#"{{"op":"mesh-qa","model":"{}","stage":3}}"#,
            esc_path(&box_glb)
        )),
        None,
    );
    let mqa_norm = parse_json(&mqa_norm_out);
    assert!(!mqa_norm.get("result").get("passed").as_bool());
    assert_eq!(file_sha256(&box_glb), box_sha, "mesh-qa mutated input");

    let mqa_gate_out = run_cli_ok(
        &["submit", "--standalone", "--json", "-"],
        Some(&format!(
            r#"{{"op":"mesh-qa","model":"{}","stage":3,"output_mode":"gate"}}"#,
            esc_path(&box_glb)
        )),
        None,
    );
    assert!(
        result_slice(&mqa_gate_out).len() <= 1800,
        "mesh-qa gate result exceeded 1800 bytes: {}",
        result_slice(&mqa_gate_out).len()
    );
    let mqa_gate = parse_json(&mqa_gate_out);
    assert_eq!(mqa_gate.get("result").get("status").as_str(), "FAIL");
    assert_eq!(file_sha256(&box_glb), box_sha, "mesh-qa gate mutated input");

    // 3. framing-qa (camera pointing away triggers OOB warning; matches src/framing.rs & thin_x3.rs)
    let fqa_norm_out = run_cli_ok(
        &["submit", "--standalone", "--json", "-"],
        Some(&format!(
            r#"{{"op":"framing-qa","model":"{}","clip":"stretch","fps":30,"start_frame":0,"end_frame":5,"camera":{{"pos":[0.0,1.0,3.0],"target":[20.0,1.0,0.0],"fov_deg":25.0}}}}"#,
            esc_path(&stretch_glb)
        )),
        None,
    );
    let fqa_norm = parse_json(&fqa_norm_out);
    let fqa_res = fqa_norm.get("result");
    assert_eq!(fqa_res.get("status").as_str(), "warn");
    assert_eq!(fqa_res.get("passed"), &Val::Null);
    assert_eq!(fqa_res.get("suggested_patches"), &Val::Null);
    assert!(
        !fqa_res.get("out_of_frame_spans").as_arr().is_empty(),
        "framing-qa must report out_of_frame_spans when camera points away"
    );
    assert_eq!(
        file_sha256(&stretch_glb),
        stretch_sha,
        "framing-qa mutated input"
    );

    let fqa_gate_out = run_cli_ok(
        &["submit", "--standalone", "--json", "-"],
        Some(&format!(
            r#"{{"op":"framing-qa","model":"{}","clip":"stretch","fps":30,"start_frame":0,"end_frame":5,"camera":{{"pos":[0.0,1.0,3.0],"target":[20.0,1.0,0.0],"fov_deg":25.0}},"output_mode":"gate"}}"#,
            esc_path(&stretch_glb)
        )),
        None,
    );
    assert!(
        result_slice(&fqa_gate_out).len() <= 1800,
        "framing-qa gate result exceeded 1800 bytes: {}",
        result_slice(&fqa_gate_out).len()
    );
    let fqa_gate = parse_json(&fqa_gate_out);
    assert_eq!(fqa_gate.get("result").get("status").as_str(), "WARN");
    assert!(
        !fqa_gate.get("result").get("failures").as_arr().is_empty(),
        "framing-qa gate must report out_of_frame failures"
    );
    assert_eq!(
        file_sha256(&stretch_glb),
        stretch_sha,
        "framing-qa gate mutated input"
    );

    // 4a. adjusted top-level array: relative path fallback from cwd
    let actor_glb = tmp.path().join("actor.glb");
    fs::copy(&stretch_glb, &actor_glb).expect("copy actor.glb");
    let sub_dir = tmp.path().join("sub");
    fs::create_dir_all(&sub_dir).expect("create sub dir");
    let sub_job = sub_dir.join("job.json");
    fs::write(
        &sub_job,
        r#"{"op":"inspect","model":"actor.glb","compact":true}"#,
    )
    .expect("write sub/job.json");
    let fallback_out = run_cli_ok(
        &["submit", "--standalone", "--json", "sub/job.json"],
        None,
        Some(tmp.path()),
    );
    let fallback_v = parse_json(&fallback_out);
    let adj_path = fallback_v.get("adjusted").as_arr();
    assert!(
        adj_path.iter().any(|row| {
            row.get("field").as_str() == "model"
                && row.get("got").as_str() == "actor.glb"
                && row.get("why").as_str() == "resolved_from_cwd"
        }),
        "expected resolved_from_cwd entry in adjusted: {adj_path:?}"
    );

    // 4b. adjusted top-level array: renderer fallback gpu -> cpu for diagnostic passes
    let diag_out_png = tmp.path().join("diag_gpu_fallback.png");
    let gpu_fb_out = run_cli_ok(
        &["submit", "--standalone", "--json", "-"],
        Some(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"gpu","passes":["rgb","zebra"],"frame":0,"width":64,"height":64,"output":"{}"}}"#,
            esc_path(&box_glb),
            esc_path(&diag_out_png)
        )),
        None,
    );
    let gpu_fb_v = parse_json(&gpu_fb_out);
    assert_eq!(gpu_fb_v.get("result").get("renderer").as_str(), "cpu");
    let adj_ren = gpu_fb_v.get("adjusted").as_arr();
    assert!(
        adj_ren.iter().any(|row| {
            row.get("field").as_str() == "renderer"
                && row.get("got").as_str() == "gpu"
                && row.get("used").as_str() == "cpu"
                && row.get("why").as_str() == "renderer_fallback"
        }),
        "expected renderer_fallback entry in adjusted: {adj_ren:?}"
    );

    // 5a. inspect --compact CLI flag core keys (12 keys)
    let compact_cli_out = run_cli_ok(
        &["inspect", "--standalone", "--compact", "--json", "-"],
        Some(&format!(
            r#"{{"op":"inspect","model":"{}"}}"#,
            esc_path(&stretch_glb)
        )),
        None,
    );
    let compact_cli_res = parse_json(&compact_cli_out);
    let compact_cli_obj = compact_cli_res.get("result").as_obj();
    for key in [
        "bounds_min",
        "bounds_max",
        "height",
        "estimated_front",
        "node_count",
        "skin_joint_count",
        "key_bones",
        "limb_axes",
        "auto_rig",
        "body",
        "mesh_nodes",
        "clips",
    ] {
        assert!(
            compact_cli_obj.contains_key(key),
            "inspect --compact missing core key '{key}'"
        );
    }

    // 5b. inspect compact:true, deep:false fast_path
    let fast_out = run_cli_ok(
        &["submit", "--standalone", "--json", "-"],
        Some(&format!(
            r#"{{"op":"inspect","model":"{}","compact":true,"deep":false}}"#,
            esc_path(&stretch_glb)
        )),
        None,
    );
    let fast_v = parse_json(&fast_out);
    let fast_res = fast_v.get("result");
    assert!(fast_res.get("fast_path").as_bool());
    let fast_obj = fast_res.as_obj();
    for key in [
        "bounds_min",
        "bounds_max",
        "height",
        "estimated_front",
        "node_count",
        "skin_joint_count",
        "auto_rig",
        "body",
        "mesh_nodes",
        "clips",
    ] {
        assert!(
            fast_obj.contains_key(key),
            "inspect fast_path missing core key '{key}'"
        );
    }
}

#[test]
fn p0_schema_ops_metadata_and_cli_bidirectional_parity() {
    let schema = formframe::parse(include_bytes!("../job.schema.json")).expect("parse schema");
    let def_ops: BTreeSet<String> = schema["$defs"]
        .obj()
        .expect("schema $defs object")
        .keys()
        .filter_map(|k| k.strip_prefix("op_").map(str::to_owned))
        .collect();
    let oneof_ops: BTreeSet<String> = schema["oneOf"]
        .items()
        .expect("schema oneOf array")
        .iter()
        .filter_map(|entry| {
            entry["$ref"]
                .s()
                .ok()
                .and_then(|s| s.strip_prefix("#/$defs/op_"))
                .map(str::to_owned)
        })
        .collect();
    let meta_names: Vec<&str> = formframe::ops::OPS.iter().map(|d| d.name).collect();
    let meta_ops: BTreeSet<String> = meta_names.iter().map(|&s| s.to_owned()).collect();

    assert_eq!(meta_names.len(), 42, "expected exactly 42 ops in OPS");
    assert_eq!(
        meta_names.len(),
        meta_ops.len(),
        "duplicate op names in formframe::ops::OPS"
    );
    assert_eq!(def_ops, meta_ops, "$defs/op_* and OPS diverged");
    assert_eq!(oneof_ops, def_ops, "root oneOf and $defs/op_* diverged");

    for op in &meta_ops {
        assert!(
            formframe::ops::lookup(op).is_some(),
            "ops::lookup({op}) returned None"
        );
    }
    assert!(formframe::ops::lookup("forma").is_none());
    assert!(formframe::ops::lookup("unknown-op").is_none());

    // tool index --json parity and size budget (<= 2048 bytes)
    let index_out = run_cli_ok(&["tool", "index", "--json"], None, None);
    assert!(
        index_out.trim_end().len() <= 2048,
        "tool index --json exceeded 2048 bytes ({}): {index_out}",
        index_out.trim_end().len()
    );
    let index_v = parse_json(&index_out);
    assert_eq!(index_v.get("total_ops").as_f64() as usize, 42);
    let mut index_ops = BTreeSet::new();
    for domain in index_v.get("domains").as_arr() {
        for op in domain.get("ops").as_arr() {
            let name = op.as_str().to_owned();
            assert!(
                index_ops.insert(name.clone()),
                "duplicate op '{name}' across tool index domains"
            );
        }
    }
    assert_eq!(index_ops, def_ops, "tool index domains[].ops != $defs/op_*");

    // formframe --help Commands: line parity
    let help_out = run_cli_ok(&["--help"], None, None);
    let commands_line = help_out
        .lines()
        .find_map(|line| line.strip_prefix("Commands: "))
        .expect("Commands: line missing from --help");
    let mut help_ops = BTreeSet::new();
    for cmd in commands_line.split(',').map(str::trim) {
        assert!(
            help_ops.insert(cmd.to_owned()),
            "duplicate command '{cmd}' in --help"
        );
    }
    assert_eq!(help_ops, def_ops, "--help Commands: != $defs/op_*");

    // Every op supports `<op> --help` starting with `formframe <op> `
    for op in &def_ops {
        let op_help = run_cli_ok(&[op.as_str(), "--help"], None, None);
        let prefix = format!("formframe {op} ");
        assert!(
            op_help.starts_with(&prefix),
            "expected `{op} --help` to start with `{prefix}`, got: {op_help}"
        );
    }

    // Retired/unknown `forma` must not print op usage
    let forma_help = run_cli_ok(&["forma", "--help"], None, None);
    assert!(
        !forma_help.contains("formframe forma ["),
        "unexpected op usage printed for `forma --help`: {forma_help}"
    );
}
