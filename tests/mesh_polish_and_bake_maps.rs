#![allow(clippy::manual_is_multiple_of, clippy::chunks_exact_to_as_chunks)]
mod common;
use common::json::{Val, parse_json};

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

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
    let bin = common::bin();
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
    let dir = common::temp_dir(std::env::temp_dir().join(format!(
        "formframe_stage2_polish_stage3_{}",
        std::process::id()
    )));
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
    let dir = common::temp_dir(std::env::temp_dir().join(format!(
        "formframe_stage2_bake_determinism_{}",
        std::process::id()
    )));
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
fn schema_has_mesh_polish_and_master_modeling_workflow() {
    let desc = run_formframe(&["tool", "describe", "--json"], None, None);
    assert_ne!(
        desc.get("$defs").get("op_mesh-polish"),
        &Val::Null,
        "missing $defs.op_mesh-polish"
    );
    let wf = desc.get("x-workflows").get("master_modeling");
    assert_eq!(wf.get("stages").as_arr().len(), 5);
    assert_eq!(wf.get("anti_programmer_art_rules").as_arr().len(), 4);
}

fn write_skinned_morph_box_glb(path: &Path) {
    use common::glb::{Gltf, build_glb, mat4_trans};

    let (p0, n0, i0) = box_geometry(0.0, 0.5, 0.0, 0.20, 0.50, 0.20);
    let vc = p0.len();
    let mut pos_flat = Vec::with_capacity(vc * 3);
    let mut nrm_flat = Vec::with_capacity(vc * 3);
    let mut joints_flat = Vec::with_capacity(vc * 4);
    let mut weights_flat = Vec::with_capacity(vc * 4);
    let mut morph_delta_flat = Vec::with_capacity(vc * 3);
    let mut min_p = [f32::INFINITY; 3];
    let mut max_p = [f32::NEG_INFINITY; 3];
    for (p, n) in p0.iter().zip(&n0) {
        for k in 0..3 {
            min_p[k] = min_p[k].min(p[k]);
            max_p[k] = max_p[k].max(p[k]);
        }
        pos_flat.extend_from_slice(p);
        nrm_flat.extend_from_slice(n);
        joints_flat.extend_from_slice(&[0u16, 1, 0, 0]);
        if p[1] < 0.5 {
            weights_flat.extend_from_slice(&[0.85f32, 0.15, 0.0, 0.0]);
        } else {
            weights_flat.extend_from_slice(&[0.20f32, 0.80, 0.0, 0.0]);
        }
        morph_delta_flat.extend_from_slice(&[0.02f32, 0.0, 0.0]);
    }
    let idx_u16: Vec<u16> = i0.iter().map(|&i| i as u16).collect();
    let mut ibm_flat = Vec::with_capacity(32);
    ibm_flat.extend_from_slice(&mat4_trans([0.0, 0.0, 0.0]));
    ibm_flat.extend_from_slice(&mat4_trans([0.0, -0.5, 0.0]));

    let mut g = Gltf {
        bin: Vec::new(),
        bvs: Vec::new(),
        accs: Vec::new(),
    };
    let pa = g.f32s(&pos_flat, "VEC3", vc, Some((min_p, max_p)));
    let na = g.f32s(&nrm_flat, "VEC3", vc, None);
    let ja = g.u16s(&joints_flat, "VEC4", vc);
    let wa = g.f32s(&weights_flat, "VEC4", vc, None);
    let ia = g.u16s(&idx_u16, "SCALAR", idx_u16.len());
    let ta = g.f32s(
        &morph_delta_flat,
        "VEC3",
        vc,
        Some(([0.02, 0.0, 0.0], [0.02, 0.0, 0.0])),
    );
    let ibm_acc = g.f32s(&ibm_flat, "MAT4", 2, None);
    let times_acc = g.f32s(&[0.0, 1.0], "SCALAR", 2, None);
    let morph_anim_acc = g.f32s(&[0.0, 0.75], "SCALAR", 2, None);
    let rot_anim_acc = g.f32s(
        &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.38268343, 0.9238795],
        "VEC4",
        2,
        None,
    );

    let doc = format!(
        concat!(
            "{{",
            "\"asset\":{{\"version\":\"2.0\"}},",
            "\"scene\":0,",
            "\"scenes\":[{{\"nodes\":[0,1]}}],",
            "\"nodes\":[",
            "{{\"name\":\"skinned_bar\",\"mesh\":0,\"skin\":0,\"weights\":[0.25]}},",
            "{{\"name\":\"joint_root\",\"children\":[2],\"translation\":[0.0,0.0,0.0]}},",
            "{{\"name\":\"joint_tip\",\"translation\":[0.0,0.5,0.0]}}",
            "],",
            "\"skins\":[{{\"joints\":[1,2],\"inverseBindMatrices\":{ibm_acc}}}],",
            "\"meshes\":[{{",
            "\"name\":\"skinned_bar\",",
            "\"weights\":[0.25],",
            "\"primitives\":[{{",
            "\"attributes\":{{\"POSITION\":{pa},\"NORMAL\":{na},\"JOINTS_0\":{ja},\"WEIGHTS_0\":{wa}}},",
            "\"indices\":{ia},",
            "\"targets\":[{{\"POSITION\":{ta}}}]",
            "}}]",
            "}}],",
            "\"animations\":[",
            "{{",
            "\"name\":\"turn\",",
            "\"samplers\":[{{\"input\":{times_acc},\"output\":{morph_anim_acc}}},{{\"input\":{times_acc},\"output\":{rot_anim_acc}}}],",
            "\"channels\":[",
            "{{\"sampler\":0,\"target\":{{\"node\":0,\"path\":\"weights\"}}}},",
            "{{\"sampler\":1,\"target\":{{\"node\":2,\"path\":\"rotation\"}}}}",
            "]",
            "}},",
            "{{",
            "\"name\":\"morph_only\",",
            "\"samplers\":[{{\"input\":{times_acc},\"output\":{morph_anim_acc}}}],",
            "\"channels\":[{{\"sampler\":0,\"target\":{{\"node\":0,\"path\":\"weights\"}}}}]",
            "}}",
            "],",
            "\"buffers\":[{{\"byteLength\":{buf_len}}}],",
            "\"bufferViews\":[{bvs}],",
            "\"accessors\":[{accs}]",
            "}}"
        ),
        buf_len = g.bin.len(),
        bvs = g.bvs.join(","),
        accs = g.accs.join(","),
        ibm_acc = ibm_acc,
        pa = pa,
        na = na,
        ja = ja,
        wa = wa,
        ia = ia,
        ta = ta,
        times_acc = times_acc,
        morph_anim_acc = morph_anim_acc,
        rot_anim_acc = rot_anim_acc,
    );
    fs::write(path, build_glb(&doc, &g.bin)).unwrap();
}

#[test]
fn mesh_polish_preserves_skinning_and_strips_orphaned_morph_metadata() {
    use formframe::{Model, json::J};

    let tmp = common::TempDir::new("stage2_polish_skin_morph");
    let dir = tmp.path();
    let raw_glb = dir.join("skinned_morph.glb");
    let bevel_glb = dir.join("polished_bevel.glb");
    let sdf_glb = dir.join("polished_sdf.glb");
    write_skinned_morph_box_glb(&raw_glb);

    let pre = Model::load(&raw_glb).unwrap();
    assert_eq!(pre.meshes[0].binds.len(), 2);
    assert_eq!(pre.meshes[0].targets.len(), 1);
    pre.clip("turn").unwrap();
    pre.clip("morph_only").unwrap();

    let raw_str = raw_glb.to_string_lossy().replace('\\', "/");
    let bevel_str = bevel_glb.to_string_lossy().replace('\\', "/");
    let sdf_str = sdf_glb.to_string_lossy().replace('\\', "/");

    let bevel_req = format!(
        r#"{{"op":"mesh-polish","model":"{raw_str}","output":"{bevel_str}","mode":"edge_bevel","bevel_radius":0.02,"segments":2}}"#
    );
    let bevel_res = run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&bevel_req),
        Some("2"),
    );
    assert_eq!(
        bevel_res.get("result").get("parts").as_arr()[0]
            .get("algorithm")
            .as_str(),
        "edge_bevel"
    );
    // Dropped morph data is reported beside the result.
    let dropped = bevel_res
        .get("adjusted")
        .as_arr_or_empty()
        .iter()
        .find(|row| row.get("field").as_str() == "model")
        .unwrap_or_else(|| panic!("no model row in adjusted: {bevel_res:?}"))
        .get("got");
    assert_eq!(dropped.get("targets").as_f64(), 1.0, "{bevel_res:?}");
    assert_eq!(
        dropped.get("weight_channels").as_f64(),
        2.0,
        "{bevel_res:?}"
    );

    let sdf_req = format!(
        r#"{{"op":"mesh-polish","model":"{raw_str}","output":"{sdf_str}","mode":"sdf_fillet","bevel_radius":0.025,"sdf_resolution":32,"taubin_iters":3}}"#
    );
    let sdf_res = run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&sdf_req),
        Some("2"),
    );
    assert_eq!(
        sdf_res.get("result").get("parts").as_arr()[0]
            .get("algorithm")
            .as_str(),
        "sdf_fillet"
    );

    for (out_glb, out_str) in [(&bevel_glb, &bevel_str), (&sdf_glb, &sdf_str)] {
        let insp_req = format!(r#"{{"op":"inspect","model":"{out_str}","compact":true}}"#);
        let insp = run_formframe(
            &["submit", "--standalone", "--json", "-"],
            Some(&insp_req),
            Some("1"),
        );
        assert!(
            insp.get("result").get("skin_joint_count").as_f64() >= 2.0,
            "expected skin_joint_count >= 2 in inspect output, got {insp:?}"
        );

        let m = Model::load(out_glb).unwrap();
        assert_eq!(m.meshes.len(), 1);
        let mesh = &m.meshes[0];
        assert_eq!(mesh.binds.len(), 2);
        assert!(mesh.targets.is_empty());
        assert!(mesh.defaults.is_empty());

        let nodes = m.doc["nodes"].items().unwrap();
        assert_eq!(nodes[0]["weights"], J::Null);
        let mid = nodes[0]["mesh"].u().unwrap();
        let mesh_doc = &m.doc["meshes"].items().unwrap()[mid];
        assert_eq!(mesh_doc["weights"], J::Null);
        let prim = &mesh_doc["primitives"].items().unwrap()[0];
        assert_eq!(prim["targets"], J::Null);

        let (_, joints) = m
            .attribute(
                prim["attributes"]["JOINTS_0"].u().unwrap(),
                mesh.verts.len(),
            )
            .unwrap();
        let (_, weights) = m
            .attribute(
                prim["attributes"]["WEIGHTS_0"].u().unwrap(),
                mesh.verts.len(),
            )
            .unwrap();
        for (v_pos, (j_row, w_row)) in mesh.verts.iter().zip(joints.iter().zip(&weights)) {
            assert!(
                j_row
                    .iter()
                    .all(|&j| (0.0..2.0).contains(&j) && j.fract() == 0.0)
            );
            assert!(w_row.iter().all(|&w| (0.0..=1.0).contains(&w)));
            let sum: f64 = w_row.iter().sum();
            assert!(
                (sum - 1.0).abs() < 1e-4,
                "expected skin weights summing to ~1.0, got {sum}"
            );
            let mut w_j0 = 0.0;
            let mut w_j1 = 0.0;
            for (&j, &w) in j_row.iter().zip(w_row) {
                if (j - 0.0).abs() < 1e-6 {
                    w_j0 += w;
                } else if (j - 1.0).abs() < 1e-6 {
                    w_j1 += w;
                }
            }
            if v_pos.1 < 0.25 {
                assert!(
                    w_j0 > 0.7,
                    "bottom vertex expected joint 0 dominant: {w_j0}"
                );
            } else if v_pos.1 > 0.75 {
                assert!(w_j1 > 0.7, "top vertex expected joint 1 dominant: {w_j1}");
            }
        }

        let anims = m.doc["animations"].items().unwrap();
        assert_eq!(anims.len(), 1, "morph-only clip must be pruned: {anims:?}");
        assert_eq!(anims[0]["name"].s().unwrap(), "turn");
        assert_eq!(anims[0]["samplers"].items().unwrap().len(), 1);
        assert!(
            anims[0]["channels"]
                .items()
                .unwrap()
                .iter()
                .all(|c| c["target"]["path"].s().unwrap() != "weights")
        );
        let clip = m.clip("turn").unwrap();
        assert!(clip.duration > 0.9);
    }
}
