mod common;
use common::json::{Val, parse_json};

use std::{
    fs,
    path::{Path, PathBuf},
};

fn run_cli(dir: &Path, threads: usize, job_json: &str) -> Val {
    let thread_count = threads.to_string();
    let out = common::run_cli(
        &[
            "submit",
            "--standalone",
            "--threads",
            &thread_count,
            "--json",
            "-",
        ],
        Some(job_json),
        Some(dir),
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        out.status.success(),
        "formframe failed:\nstdout={stdout}\nstderr={stderr}"
    );
    parse_json(&stdout)
}

fn read_glb(path: &Path) -> (Val, Vec<u8>) {
    let bytes = fs::read(path).unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let doc = parse_json(std::str::from_utf8(&bytes[20..20 + json_len]).unwrap());
    let bin_start = 20 + json_len + 8;
    (doc, bytes[bin_start..].to_vec())
}

type SkinInput<'a> = (&'a [[u16; 4]], &'a [[f32; 4]], &'a [[f32; 3]]);

fn write_gltf_mesh(
    dir: &Path,
    file: &str,
    verts: &[[f32; 3]],
    tris: &[[u16; 3]],
    uvs: Option<&[[f32; 2]]>,
    skin: Option<SkinInput<'_>>,
) -> PathBuf {
    let mut bin = Vec::new();
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for v in verts {
        for k in 0..3 {
            bin.extend_from_slice(&v[k].to_le_bytes());
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
        }
    }
    let pos_len = bin.len();

    let uv_off = bin.len();
    if let Some(uv) = uvs {
        for row in uv {
            bin.extend_from_slice(&row[0].to_le_bytes());
            bin.extend_from_slice(&row[1].to_le_bytes());
        }
    }
    let uv_len = bin.len() - uv_off;

    let j_off = bin.len();
    if let Some((joints, _, _)) = skin {
        for j in joints {
            for &k in j {
                bin.extend_from_slice(&k.to_le_bytes());
            }
        }
    }
    let j_len = bin.len() - j_off;

    let w_off = bin.len();
    if let Some((_, weights, _)) = skin {
        for w in weights {
            for &k in w {
                bin.extend_from_slice(&k.to_le_bytes());
            }
        }
    }
    let w_len = bin.len() - w_off;

    let ibm_off = bin.len();
    if let Some((_, _, bone_pos)) = skin {
        for p in bone_pos {
            let m: [f32; 16] = [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -p[0], -p[1], -p[2],
                1.0,
            ];
            for v in m {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    let ibm_len = bin.len() - ibm_off;

    let idx_off = bin.len();
    for [a, b, c] in tris {
        bin.extend_from_slice(&a.to_le_bytes());
        bin.extend_from_slice(&b.to_le_bytes());
        bin.extend_from_slice(&c.to_le_bytes());
    }
    let idx_len = bin.len() - idx_off;
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let bin_name = format!("{file}.bin");
    fs::write(dir.join(&bin_name), &bin).unwrap();

    let mut views = vec![format!(
        r#"{{"buffer":0,"byteOffset":0,"byteLength":{pos_len}}}"#
    )];
    let mut accessors = vec![format!(
        r#"{{"bufferView":0,"componentType":5126,"count":{},"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}}"#,
        verts.len(),
        lo[0],
        lo[1],
        lo[2],
        hi[0],
        hi[1],
        hi[2]
    )];
    let mut attrs = vec![r#""POSITION":0"#.to_string()];

    if uvs.is_some() {
        let bv = views.len();
        let ac = accessors.len();
        views.push(format!(
            r#"{{"buffer":0,"byteOffset":{uv_off},"byteLength":{uv_len}}}"#
        ));
        accessors.push(format!(
            r#"{{"bufferView":{bv},"componentType":5126,"count":{},"type":"VEC2"}}"#,
            verts.len()
        ));
        attrs.push(format!(r#""TEXCOORD_0":{ac}"#));
    }

    let mut skins_json = String::new();
    let mut nodes_json = r#"[{"name":"Body","mesh":0}]"#.to_string();
    let mut scene_nodes = "[0]".to_string();

    if let Some((_, _, bone_pos)) = skin {
        let j_bv = views.len();
        let j_ac = accessors.len();
        views.push(format!(
            r#"{{"buffer":0,"byteOffset":{j_off},"byteLength":{j_len}}}"#
        ));
        accessors.push(format!(
            r#"{{"bufferView":{j_bv},"componentType":5123,"count":{},"type":"VEC4"}}"#,
            verts.len()
        ));
        attrs.push(format!(r#""JOINTS_0":{j_ac}"#));

        let w_bv = views.len();
        let w_ac = accessors.len();
        views.push(format!(
            r#"{{"buffer":0,"byteOffset":{w_off},"byteLength":{w_len}}}"#
        ));
        accessors.push(format!(
            r#"{{"bufferView":{w_bv},"componentType":5126,"count":{},"type":"VEC4"}}"#,
            verts.len()
        ));
        attrs.push(format!(r#""WEIGHTS_0":{w_ac}"#));

        let ibm_bv = views.len();
        let ibm_ac = accessors.len();
        views.push(format!(
            r#"{{"buffer":0,"byteOffset":{ibm_off},"byteLength":{ibm_len}}}"#
        ));
        accessors.push(format!(
            r#"{{"bufferView":{ibm_bv},"componentType":5126,"count":{},"type":"MAT4"}}"#,
            bone_pos.len()
        ));

        let mut joint_ids = Vec::new();
        let mut node_entries = Vec::new();
        for (bi, pos) in bone_pos.iter().enumerate() {
            let nid = bi + 1;
            joint_ids.push(nid.to_string());
            let mut tr = *pos;
            if bi > 0 {
                let prev = bone_pos[bi - 1];
                tr = [pos[0] - prev[0], pos[1] - prev[1], pos[2] - prev[2]];
            }
            let child_part = if bi + 1 < bone_pos.len() {
                format!(r#","children":[{}]"#, nid + 1)
            } else {
                String::new()
            };
            node_entries.push(format!(
                r#"{{"name":"Bone{bi}","translation":[{},{},{}]{child_part}}}"#,
                tr[0], tr[1], tr[2]
            ));
        }
        nodes_json = format!(
            r#"[{{"name":"Body","mesh":0,"skin":0}},{}]"#,
            node_entries.join(",")
        );
        scene_nodes = "[0,1]".to_string();
        skins_json = format!(
            r#","skins":[{{"joints":[{}],"inverseBindMatrices":{ibm_ac}}}]"#,
            joint_ids.join(",")
        );
    }

    let idx_bv = views.len();
    let idx_ac = accessors.len();
    views.push(format!(
        r#"{{"buffer":0,"byteOffset":{idx_off},"byteLength":{idx_len}}}"#
    ));
    accessors.push(format!(
        r#"{{"bufferView":{idx_bv},"componentType":5123,"count":{},"type":"SCALAR"}}"#,
        tris.len() * 3
    ));

    let gltf = format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "scene": 0,
  "scenes": [{{"nodes": {scene_nodes}}}],
  "nodes": {nodes_json},
  "materials": [{{"pbrMetallicRoughness": {{"baseColorFactor": [0.8, 0.8, 0.8, 1.0], "roughnessFactor": 0.6}}}}],
  "meshes": [{{
    "primitives": [{{
      "attributes": {{{attrs}}},
      "indices": {idx_ac},
      "material": 0
    }}]
  }}]{skins_json},
  "buffers": [{{"uri": "{bin_name}", "byteLength": {bin_len}}}],
  "bufferViews": [{views}],
  "accessors": [{accessors}]
}}"#,
        attrs = attrs.join(","),
        bin_len = bin.len(),
        views = views.join(","),
        accessors = accessors.join(",")
    );

    let out_path = dir.join(file);
    fs::write(&out_path, gltf).unwrap();
    out_path
}

fn clean_box_gltf(dir: &Path, name: &str) -> PathBuf {
    let corners = [
        [-0.5f32, -0.5, -0.5],
        [0.5, -0.5, -0.5],
        [0.5, 0.5, -0.5],
        [-0.5, 0.5, -0.5],
        [-0.5, -0.5, 0.5],
        [0.5, -0.5, 0.5],
        [0.5, 0.5, 0.5],
        [-0.5, 0.5, 0.5],
    ];
    let quads = [
        [0, 3, 2, 1],
        [4, 5, 6, 7],
        [0, 1, 5, 4],
        [3, 7, 6, 2],
        [0, 4, 7, 3],
        [1, 2, 6, 5],
    ];
    let mut verts = Vec::new();
    let mut tris = Vec::new();
    let mut uvs = Vec::new();
    for (fi, q) in quads.iter().enumerate() {
        let col = (fi % 3) as f32;
        let row = (fi / 3) as f32;
        let u0 = col / 3.0 + 0.02;
        let u1 = (col + 1.0) / 3.0 - 0.02;
        let v0 = row / 2.0 + 0.02;
        let v1 = (row + 1.0) / 2.0 - 0.02;
        let base = verts.len() as u16;
        for &ci in q {
            verts.push(corners[ci]);
        }
        uvs.extend([[u0, v0], [u1, v0], [u1, v1], [u0, v1]]);
        tris.push([base, base + 1, base + 2]);
        tris.push([base, base + 2, base + 3]);
    }
    write_gltf_mesh(dir, name, &verts, &tris, Some(&uvs), None)
}

#[test]
fn inspect_detects_mesh_and_uv_defects_and_hides_warnings_when_clean() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_retopo_inspect_health_{}", std::process::id())),
    );
    clean_box_gltf(&dir, "clean_box.gltf");

    let clean_compact = run_cli(
        &dir,
        2,
        r#"{"op":"inspect","model":"clean_box.gltf","compact":true}"#,
    );
    let clean_res = clean_compact.get("result");
    assert_eq!(
        clean_res.get("mesh_health_warnings"),
        &Val::Null,
        "healthy mesh must omit mesh_health_warnings in compact mode"
    );

    let clean_full = run_cli(&dir, 2, r#"{"op":"inspect","model":"clean_box.gltf"}"#);
    let ch = clean_full.get("result").get("mesh_health");
    assert!(ch.get("watertight").as_bool());
    assert_eq!(ch.get("non_manifold_edges").as_f64() as usize, 0);
    assert_eq!(ch.get("self_intersections").as_f64() as usize, 0);
    assert!(ch.get("uv_overlap_pct").as_f64() < 0.01);

    // Dirty mesh: non-manifold fin edge + sliver needle + crossing self-intersection + overlapping UVs
    let verts = vec![
        [0.0f32, 0.0, 0.0], // 0
        [12.0, 0.0, 0.0],   // 1
        [6.0, 0.15, 0.0],   // 2: sliver vertex
        [6.0, 3.0, 0.0],    // 3: fin 2
        [6.0, 0.0, 3.0],    // 4: fin 3 -> edge (0,1) shared by 3 tris!
        [3.0, 1.0, -1.0],   // 5: crossing triangle pierces tri (0,1,3)
        [3.0, 1.0, 1.0],    // 6
        [3.0, -0.5, 0.0],   // 7
    ];
    let tris = vec![[0, 1, 2], [0, 1, 3], [0, 1, 4], [5, 6, 7]];
    let uvs = vec![
        [0.0, 0.0],
        [1.0, 0.0],
        [0.5, 1.0],
        [0.6, 0.9],
        [0.4, 0.95],
        [0.0, 0.0],
        [1.0, 0.0],
        [0.5, 1.0],
    ];
    write_gltf_mesh(&dir, "dirty.gltf", &verts, &tris, Some(&uvs), None);

    let dirty_full = run_cli(&dir, 2, r#"{"op":"inspect","model":"dirty.gltf"}"#);
    let dh = dirty_full.get("result").get("mesh_health");
    assert!(dh.get("non_manifold_edges").as_f64() >= 1.0);
    assert!(dh.get("non_manifold_vertices").as_f64() >= 2.0);
    assert!(dh.get("self_intersections").as_f64() >= 1.0);
    assert!(dh.get("bad_aspect_triangles").as_f64() >= 1.0);
    assert!(dh.get("min_angle_deg").as_f64() < 5.0);
    assert!(dh.get("uv_overlap_pct").as_f64() > 10.0);
    assert!(!dh.get("warnings").as_arr().is_empty());

    let dirty_compact = run_cli(
        &dir,
        2,
        r#"{"op":"inspect","model":"dirty.gltf","compact":true}"#,
    );
    let warns = dirty_compact
        .get("result")
        .get("mesh_health_warnings")
        .as_arr();
    assert!(
        !warns.is_empty(),
        "compact mode must expose warnings when mesh anomalies exist"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn retopo_sliver_purification_improves_quality_preserves_volume_skin_and_determinism() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_retopo_purify_{}", std::process::id())),
    );
    let cols = 12usize;
    let ring_ys = [0.0f32, 0.25, 0.50, 0.75, 1.00, 1.25, 1.50, 1.75, 2.00];
    let radius = 0.55f32;
    let mut verts = Vec::new();
    let mut uvs = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    let mut tris = Vec::new();

    for (ri, &base_y) in ring_ys.iter().enumerate() {
        let twist = (ri as f32) * 0.14;
        for ci in 0..=cols {
            let y = if ri == 4 && ci > 0 && ci < cols {
                0.765
            } else {
                base_y
            };
            let wy = ((y - 0.5) / 1.0).clamp(0.0, 1.0);
            let frac = ci as f32 / cols as f32;
            let ang = ((ci % cols) as f32 / cols as f32) * std::f32::consts::TAU + twist;
            verts.push([radius * ang.cos(), y, radius * ang.sin()]);
            uvs.push([frac, y / 2.0]);
            joints.push([0, 1, 0, 0]);
            weights.push([1.0 - wy, wy, 0.0, 0.0]);
        }
    }
    let stride = (cols + 1) as u16;
    for ri in 0..ring_ys.len() - 1 {
        for ci in 0..cols {
            let a = (ri as u16) * stride + ci as u16;
            let b = a + 1;
            let c = a + stride + 1;
            let d = a + stride;
            // Alternate stretched diagonal to create flip-eligible quads across non-seam interior
            if (ri + ci) % 2 == 0 {
                tris.push([a, b, c]);
                tris.push([a, c, d]);
            } else {
                tris.push([a, b, d]);
                tris.push([b, c, d]);
            }
        }
    }
    let bot_c = verts.len() as u16;
    verts.push([0.0, 0.0, 0.0]);
    uvs.push([0.5, 0.0]);
    joints.push([0, 1, 0, 0]);
    weights.push([1.0, 0.0, 0.0, 0.0]);

    let top_c = verts.len() as u16;
    verts.push([0.0, 2.0, 0.0]);
    uvs.push([0.5, 1.0]);
    joints.push([0, 1, 0, 0]);
    weights.push([0.0, 1.0, 0.0, 0.0]);

    let top_ring = ((ring_ys.len() - 1) as u16) * stride;
    for ci in 0..cols as u16 {
        tris.push([bot_c, ci + 1, ci]);
        tris.push([top_c, top_ring + ci, top_ring + ci + 1]);
    }

    let bones = [[0.0f32, 0.0, 0.0], [0.0, 1.0, 0.0]];
    write_gltf_mesh(
        &dir,
        "skinned_sliver.gltf",
        &verts,
        &tris,
        Some(&uvs),
        Some((&joints, &weights, &bones)),
    );

    let r1 = run_cli(
        &dir,
        1,
        r#"{"op":"retopo","model":"skinned_sliver.gltf","output":"purified_t1.glb","ratio":1.0,"purify_slivers":true,"smooth_iters":4,"edge_flip_iters":6,"preserve_skin":true}"#,
    );
    let _r2 = run_cli(
        &dir,
        4,
        r#"{"op":"retopo","model":"skinned_sliver.gltf","output":"purified_t4.glb","ratio":1.0,"purify_slivers":true,"smooth_iters":4,"edge_flip_iters":6,"preserve_skin":true}"#,
    );
    assert_eq!(
        fs::read(dir.join("purified_t1.glb")).unwrap(),
        fs::read(dir.join("purified_t4.glb")).unwrap(),
        "1-thread and 4-thread retopo must produce 100% deterministic identical GLB bytes"
    );

    let res = r1.get("result");
    assert!(res.get("skin_preserved").as_bool());
    let stats = res.get("purify_stats");
    assert!(
        stats.get("edge_flips").as_f64() > 0.0,
        "expected Delaunay edge flips > 0, got {stats:?}"
    );
    assert!(
        stats.get("volume_drift_pct").as_f64().abs() < 2.0,
        "volume drift exceeded 2%: {stats:?}"
    );

    let hb = res.get("mesh_health_before");
    let ha = res.get("mesh_health");
    assert!(
        ha.get("min_angle_deg").as_f64() > hb.get("min_angle_deg").as_f64(),
        "expected min_angle_deg improvement: before={} after={}",
        hb.get("min_angle_deg").as_f64(),
        ha.get("min_angle_deg").as_f64()
    );
    assert!(
        ha.get("bad_aspect_pct").as_f64() < hb.get("bad_aspect_pct").as_f64(),
        "expected bad_aspect_pct reduction: before={} after={}",
        hb.get("bad_aspect_pct").as_f64(),
        ha.get("bad_aspect_pct").as_f64()
    );
    assert!(ha.get("watertight").as_bool());
    assert!(ha.get("uv_overlap_pct").as_f64() < 0.05);

    // Verify exported GLB retains normalized WEIGHTS_0 with blended joint weights
    let (doc, bin) = read_glb(&dir.join("purified_t1.glb"));
    let prim = &doc.get("meshes").as_arr()[0].get("primitives").as_arr()[0];
    let w_acc_idx = prim.get("attributes").get("WEIGHTS_0").as_f64() as usize;
    let w_acc = &doc.get("accessors").as_arr()[w_acc_idx];
    let count = w_acc.get("count").as_f64() as usize;
    let bv = &doc.get("bufferViews").as_arr()[w_acc.get("bufferView").as_f64() as usize];
    let off = match bv.get("byteOffset") {
        Val::Num(n) => *n as usize,
        _ => 0,
    };
    let mut blended = 0usize;
    for vi in 0..count {
        let base = off + vi * 16;
        let w = [0, 1, 2, 3]
            .map(|k| f32::from_le_bytes(bin[base + k * 4..base + (k + 1) * 4].try_into().unwrap()));
        let sum: f32 = w.iter().sum();
        assert!((sum - 1.0).abs() < 1e-4, "weights do not sum to 1: {w:?}");
        if w[0] > 0.1 && w[1] > 0.1 {
            blended += 1;
        }
    }
    assert!(blended > 0, "blended joint skin weights were lost");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn retopo_align_joint_loops_and_hard_surface_crease_normals() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_retopo_loops_creases_{}", std::process::id())),
    );

    // 1. Segmented limb cylinder decimated with align_joint_loops
    let cols = 10usize;
    let rings = 10usize;
    let mut verts = Vec::new();
    let mut uvs = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    let mut tris = Vec::new();
    for ri in 0..=rings {
        let y = (ri as f32) * 0.3;
        let wy = ((y - 0.9) / 1.2).clamp(0.0, 1.0);
        for ci in 0..=cols {
            let frac = ci as f32 / cols as f32;
            let ang = ((ci % cols) as f32 / cols as f32) * std::f32::consts::TAU;
            verts.push([0.25 * ang.cos(), y, 0.25 * ang.sin()]);
            uvs.push([frac, y / 3.0]);
            joints.push([0, 1, 0, 0]);
            weights.push([1.0 - wy, wy, 0.0, 0.0]);
        }
    }
    let stride = (cols + 1) as u16;
    for ri in 0..rings {
        for ci in 0..cols {
            let a = (ri as u16) * stride + ci as u16;
            let b = a + 1;
            let c = a + stride + 1;
            let d = a + stride;
            tris.push([a, b, c]);
            tris.push([a, c, d]);
        }
    }
    let bot_c = verts.len() as u16;
    verts.push([0.0, 0.0, 0.0]);
    uvs.push([0.5, 0.0]);
    joints.push([0, 1, 0, 0]);
    weights.push([1.0, 0.0, 0.0, 0.0]);
    let top_c = verts.len() as u16;
    verts.push([0.0, 3.0, 0.0]);
    uvs.push([0.5, 1.0]);
    joints.push([0, 1, 0, 0]);
    weights.push([0.0, 1.0, 0.0, 0.0]);
    let top_ring = (rings as u16) * stride;
    for ci in 0..cols as u16 {
        tris.push([bot_c, ci + 1, ci]);
        tris.push([top_c, top_ring + ci, top_ring + ci + 1]);
    }
    let bones = [[0.0f32, 0.0, 0.0], [0.0, 1.5, 0.0]];
    write_gltf_mesh(
        &dir,
        "limb.gltf",
        &verts,
        &tris,
        Some(&uvs),
        Some((&joints, &weights, &bones)),
    );

    let loop_a = run_cli(
        &dir,
        2,
        r#"{"op":"retopo","model":"limb.gltf","output":"limb_loop_a.glb","ratio":0.6,"joint_protect":4,"align_joint_loops":5.0,"smooth_iters":1}"#,
    );
    let _loop_b = run_cli(
        &dir,
        2,
        r#"{"op":"retopo","model":"limb.gltf","output":"limb_loop_b.glb","ratio":0.6,"joint_protect":4,"align_joint_loops":5.0,"smooth_iters":1}"#,
    );
    assert_eq!(
        fs::read(dir.join("limb_loop_a.glb")).unwrap(),
        fs::read(dir.join("limb_loop_b.glb")).unwrap()
    );
    assert!(loop_a.get("result").get("skin_preserved").as_bool());

    // 2. Unsplit sharp box: crease_angle_deg=35 splits normals across 90-deg ridges
    let box_v = vec![
        [-0.5f32, -0.5, -0.5],
        [0.5, -0.5, -0.5],
        [0.5, 0.5, -0.5],
        [-0.5, 0.5, -0.5],
        [-0.5, -0.5, 0.5],
        [0.5, -0.5, 0.5],
        [0.5, 0.5, 0.5],
        [-0.5, 0.5, 0.5],
    ];
    let box_t = vec![
        [0, 3, 2],
        [0, 2, 1],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [3, 7, 6],
        [3, 6, 2],
        [0, 4, 7],
        [0, 7, 3],
        [1, 2, 6],
        [1, 6, 5],
    ];
    write_gltf_mesh(&dir, "sharp_box.gltf", &box_v, &box_t, None, None);

    let crease_res = run_cli(
        &dir,
        2,
        r#"{"op":"retopo","model":"sharp_box.gltf","output":"sharp_creased.glb","ratio":1.0,"crease_angle_deg":35.0,"smooth_iters":2}"#,
    );
    let (cdoc, cbin) = read_glb(&dir.join("sharp_creased.glb"));
    let cprim = &cdoc.get("meshes").as_arr()[0].get("primitives").as_arr()[0];
    let n_acc_idx = cprim.get("attributes").get("NORMAL").as_f64() as usize;
    let n_acc = &cdoc.get("accessors").as_arr()[n_acc_idx];
    let n_count = n_acc.get("count").as_f64() as usize;
    assert_eq!(
        n_count, 24,
        "90-deg sharp corners must split into 24 corner normals, got {n_count}"
    );
    let nbv = &cdoc.get("bufferViews").as_arr()[n_acc.get("bufferView").as_f64() as usize];
    let noff = match nbv.get("byteOffset") {
        Val::Num(n) => *n as usize,
        _ => 0,
    };
    for ni in 0..n_count {
        let base = noff + ni * 12;
        let nx = f32::from_le_bytes(cbin[base..base + 4].try_into().unwrap()).abs();
        let ny = f32::from_le_bytes(cbin[base + 4..base + 8].try_into().unwrap()).abs();
        let nz = f32::from_le_bytes(cbin[base + 8..base + 12].try_into().unwrap()).abs();
        assert!(
            nx.max(ny).max(nz) > 0.99,
            "crease normal was averaged/blurred: ({nx},{ny},{nz})"
        );
    }
    assert!(
        crease_res
            .get("result")
            .get("mesh_health")
            .get("watertight")
            .as_bool()
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn skin_aware_retopo_keeps_uv_seams_watertight_and_assemble_mirror_keeps_winding() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_retopo_seam_and_mirror_{}", std::process::id())),
    );

    // 1. Watertight UV sphere with explicit duplicated meridian seam vertices (20 rings x 36 segs)
    let rings = 20usize;
    let segs = 36usize;
    let mut sv = Vec::new();
    let mut suv = Vec::new();
    let mut st = Vec::new();
    let mut sj = Vec::new();
    let mut sw = Vec::new();
    for r in 0..=rings {
        let phi = std::f32::consts::PI * (r as f32 / rings as f32);
        let y = phi.cos();
        let rad = phi.sin();
        for s in 0..=segs {
            let theta = std::f32::consts::TAU * (s as f32 / segs as f32);
            let x = rad * theta.cos();
            let z = rad * theta.sin();
            sv.push([x, y, z]);
            suv.push([s as f32 / segs as f32, r as f32 / rings as f32]);
            sj.push([0, 0, 0, 0]);
            sw.push([1.0, 0.0, 0.0, 0.0]);
        }
    }
    let stride = segs + 1;
    for r in 0..rings {
        for s in 0..segs {
            let a = (r * stride + s) as u16;
            let b = a + 1;
            let c = ((r + 1) * stride + s) as u16;
            let d = c + 1;
            if r > 0 {
                st.push([a, b, c]);
            }
            if r + 1 < rings {
                st.push([b, d, c]);
            }
        }
    }
    write_gltf_mesh(
        &dir,
        "uv_sphere.gltf",
        &sv,
        &st,
        Some(&suv),
        Some((&sj, &sw, &[[0.0, 0.0, 0.0]])),
    );
    let r_out = run_cli(
        &dir,
        2,
        r#"{"op":"retopo","model":"uv_sphere.gltf","output":"uv_sphere_retopo.glb","mode":"skin_aware","ratio":0.35}"#,
    );
    let mh = r_out.get("result").get("mesh_health");
    assert!(
        mh.get("watertight").as_bool(),
        "retopo opened UV seams on watertight sphere: {mh:?}"
    );
    assert_eq!(mh.get("boundary_loops").as_f64() as usize, 0);

    // Count spatial open edges directly from the exported GLB
    let (rdoc, rbin) = read_glb(&dir.join("uv_sphere_retopo.glb"));
    let rprim = &rdoc.get("meshes").as_arr()[0].get("primitives").as_arr()[0];
    let p_acc =
        &rdoc.get("accessors").as_arr()[rprim.get("attributes").get("POSITION").as_f64() as usize];
    let p_bv = &rdoc.get("bufferViews").as_arr()[p_acc.get("bufferView").as_f64() as usize];
    let p_off = match p_bv.get("byteOffset") {
        Val::Num(n) => *n as usize,
        _ => 0,
    };
    let p_cnt = p_acc.get("count").as_f64() as usize;
    let rverts: Vec<[f32; 3]> = (0..p_cnt)
        .map(|i| {
            let b = p_off + i * 12;
            [
                f32::from_le_bytes(rbin[b..b + 4].try_into().unwrap()),
                f32::from_le_bytes(rbin[b + 4..b + 8].try_into().unwrap()),
                f32::from_le_bytes(rbin[b + 8..b + 12].try_into().unwrap()),
            ]
        })
        .collect();
    let i_acc = &rdoc.get("accessors").as_arr()[rprim.get("indices").as_f64() as usize];
    let i_bv = &rdoc.get("bufferViews").as_arr()[i_acc.get("bufferView").as_f64() as usize];
    let i_off = match i_bv.get("byteOffset") {
        Val::Num(n) => *n as usize,
        _ => 0,
    };
    let i_cnt = i_acc.get("count").as_f64() as usize;
    let i_comp = i_acc.get("componentType").as_f64() as usize;
    let mut sp_edges = std::collections::BTreeMap::<([u32; 3], [u32; 3]), usize>::new();
    let ridx: Vec<usize> = (0..i_cnt)
        .map(|k| {
            if i_comp == 5125 {
                let b = i_off + k * 4;
                u32::from_le_bytes(rbin[b..b + 4].try_into().unwrap()) as usize
            } else {
                let b = i_off + k * 2;
                u16::from_le_bytes(rbin[b..b + 2].try_into().unwrap()) as usize
            }
        })
        .collect();
    let pk = |p: [f32; 3]| {
        [
            (p[0] * 1e4).round() as i64 as u32,
            (p[1] * 1e4).round() as i64 as u32,
            (p[2] * 1e4).round() as i64 as u32,
        ]
    };
    for tri in ridx.as_chunks::<3>().0 {
        for e in 0..3 {
            let ka = pk(rverts[tri[e]]);
            let kb = pk(rverts[tri[(e + 1) % 3]]);
            if ka != kb {
                let key = if ka <= kb { (ka, kb) } else { (kb, ka) };
                *sp_edges.entry(key).or_insert(0) += 1;
            }
        }
    }
    let open_spatial = sp_edges.values().filter(|&&c| c != 2).count();
    assert_eq!(
        open_spatial, 0,
        "expected 0 spatial open edges after skin_aware retopo on UV sphere"
    );

    // 2. assemble weight_transfer with negative-determinant mirrored scale preserves outward winding
    let qv = vec![
        [-0.2, -0.2, 0.0],
        [0.2, -0.2, 0.0],
        [0.2, 0.2, 0.0],
        [-0.2, 0.2, 0.0],
    ];
    let qt = vec![[0, 1, 2], [0, 2, 3]];
    write_gltf_mesh(&dir, "prop_quad.gltf", &qv, &qt, None, None);
    let _ = run_cli(
        &dir,
        2,
        r#"{"op":"assemble","model":"uv_sphere.gltf","attach":[{"model":"prop_quad.gltf","mode":"weight_transfer","name":"mirrored_quad","scale":[-1,1,1]}],"output":"assembled_mirror.glb"}"#,
    );
    let (adoc, abin) = read_glb(&dir.join("assembled_mirror.glb"));
    let ameshes = adoc.get("meshes").as_arr();
    let mprim = &ameshes.last().unwrap().get("primitives").as_arr()[0];
    let ap_acc =
        &adoc.get("accessors").as_arr()[mprim.get("attributes").get("POSITION").as_f64() as usize];
    let an_acc =
        &adoc.get("accessors").as_arr()[mprim.get("attributes").get("NORMAL").as_f64() as usize];
    let ai_acc = &adoc.get("accessors").as_arr()[mprim.get("indices").as_f64() as usize];
    let read_v3 = |acc: &Val| {
        let bv = &adoc.get("bufferViews").as_arr()[acc.get("bufferView").as_f64() as usize];
        let off = match bv.get("byteOffset") {
            Val::Num(n) => *n as usize,
            _ => 0,
        };
        let cnt = acc.get("count").as_f64() as usize;
        (0..cnt)
            .map(|i| {
                let b = off + i * 12;
                [
                    f32::from_le_bytes(abin[b..b + 4].try_into().unwrap()) as f64,
                    f32::from_le_bytes(abin[b + 4..b + 8].try_into().unwrap()) as f64,
                    f32::from_le_bytes(abin[b + 8..b + 12].try_into().unwrap()) as f64,
                ]
            })
            .collect::<Vec<_>>()
    };
    let ap = read_v3(ap_acc);
    let an = read_v3(an_acc);
    let ai_bv = &adoc.get("bufferViews").as_arr()[ai_acc.get("bufferView").as_f64() as usize];
    let ai_off = match ai_bv.get("byteOffset") {
        Val::Num(n) => *n as usize,
        _ => 0,
    };
    let ai_cnt = ai_acc.get("count").as_f64() as usize;
    let aidx: Vec<usize> = (0..ai_cnt)
        .map(|k| {
            let b = ai_off + k * 2;
            u16::from_le_bytes(abin[b..b + 2].try_into().unwrap()) as usize
        })
        .collect();
    for tri in aidx.as_chunks::<3>().0 {
        let [a, b, c] = [ap[tri[0]], ap[tri[1]], ap[tri[2]]];
        let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let gn = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        let vn = an[tri[0]];
        let dot = gn[0] * vn[0] + gn[1] * vn[1] + gn[2] * vn[2];
        assert!(
            dot > 0.0,
            "mirrored weight_transfer winding is inverted: dot={dot}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn retopo_reports_whether_the_collapse_reached_target_faces() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_retopo_target_{}", std::process::id())),
    );
    // A closed unit sphere (octahedron split three times, 512 faces): plenty of free collapses.
    let mut verts: Vec<[f32; 3]> = vec![
        [1., 0., 0.],
        [-1., 0., 0.],
        [0., 1., 0.],
        [0., -1., 0.],
        [0., 0., 1.],
        [0., 0., -1.],
    ];
    let mut tris: Vec<[u16; 3]> = vec![
        [0, 2, 4],
        [2, 1, 4],
        [1, 3, 4],
        [3, 0, 4],
        [2, 0, 5],
        [1, 2, 5],
        [3, 1, 5],
        [0, 3, 5],
    ];
    for _ in 0..3 {
        let mut mid = std::collections::BTreeMap::new();
        let mut next = vec![];
        for [a, b, c] in tris {
            let [ab, bc, ca] = [(a, b), (b, c), (c, a)].map(|(i, j)| {
                *mid.entry((i.min(j), i.max(j))).or_insert_with(|| {
                    let (p, q) = (verts[i as usize], verts[j as usize]);
                    let s = [0, 1, 2].map(|k| p[k] + q[k]);
                    let l = s.iter().map(|x| x * x).sum::<f32>().sqrt();
                    verts.push(s.map(|x| x / l));
                    (verts.len() - 1) as u16
                })
            });
            next.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
        }
        tris = next;
    }
    write_gltf_mesh(&dir, "sphere.gltf", &verts, &tris, None, None);
    let half = run_cli(
        &dir,
        2,
        r#"{"op":"retopo","model":"sphere.gltf","output":"sphere_half.glb","ratio":0.5}"#,
    );
    let r = half.get("result");
    assert_eq!(r.get("target_faces").as_f64(), 256.0, "{r:?}");
    assert!(r.get("target_reached").as_bool(), "{r:?}");
    assert!(r.get("faces_after").as_f64() <= 256.0, "{r:?}");
    assert!(
        !r.get("warnings")
            .as_arr_or_empty()
            .iter()
            .any(|w| w.as_str().starts_with("retopo:")),
        "{r:?}"
    );
    // A tetrahedron: every edge collapse folds two faces onto each other, so it stays at 4.
    let tet = [[0f32, 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    write_gltf_mesh(
        &dir,
        "tet.gltf",
        &tet,
        &[[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        None,
        None,
    );
    let stuck = run_cli(
        &dir,
        2,
        r#"{"op":"retopo","model":"tet.gltf","output":"tet_low.glb","target_faces":1}"#,
    );
    let r = stuck.get("result");
    assert_eq!(r.get("faces_after").as_f64(), 4.0, "{r:?}");
    assert!(!r.get("target_reached").as_bool(), "{r:?}");
    assert!(
        r.get("warnings").as_arr().iter().any(|w| w
            .as_str()
            .starts_with("retopo: missed its target by 3 triangles")),
        "{r:?}"
    );
    let _ = fs::remove_dir_all(&dir);
}
