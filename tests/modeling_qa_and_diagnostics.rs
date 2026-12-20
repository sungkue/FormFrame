#![allow(
    clippy::needless_range_loop,
    clippy::chunks_exact_to_as_chunks,
    clippy::bool_assert_comparison,
    clippy::collapsible_if
)]
mod common;
use common::json::{Val, parse_json};

use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
};

fn write_glb(path: &Path, name: &str, pos: &[[f32; 3]], norm: &[[f32; 3]], idx: &[u32]) {
    let mut min_p = [f32::INFINITY; 3];
    let mut max_p = [f32::NEG_INFINITY; 3];
    for p in pos {
        for k in 0..3 {
            min_p[k] = min_p[k].min(p[k]);
            max_p[k] = max_p[k].max(p[k]);
        }
    }
    let mut bin = Vec::new();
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

    let json_str = format!(
        concat!(
            "{{",
            "\"asset\":{{\"version\":\"2.0\"}},",
            "\"scene\":0,",
            "\"scenes\":[{{\"nodes\":[0]}}],",
            "\"nodes\":[{{\"name\":\"{name}\",\"mesh\":0}}],",
            "\"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":0,\"NORMAL\":1}},\"indices\":2}}]}}],",
            "\"buffers\":[{{\"byteLength\":{buf_len}}}],",
            "\"bufferViews\":[",
            "{{\"buffer\":0,\"byteOffset\":{pos_off},\"byteLength\":{pos_len},\"target\":34962}},",
            "{{\"buffer\":0,\"byteOffset\":{norm_off},\"byteLength\":{norm_len},\"target\":34962}},",
            "{{\"buffer\":0,\"byteOffset\":{idx_off},\"byteLength\":{idx_len},\"target\":34963}}",
            "],",
            "\"accessors\":[",
            "{{\"bufferView\":0,\"componentType\":5126,\"count\":{vcount},\"type\":\"VEC3\",\"min\":[{min0},{min1},{min2}],\"max\":[{max0},{max1},{max2}]}},",
            "{{\"bufferView\":1,\"componentType\":5126,\"count\":{vcount},\"type\":\"VEC3\"}},",
            "{{\"bufferView\":2,\"componentType\":5125,\"count\":{icount},\"type\":\"SCALAR\"}}",
            "]",
            "}}"
        ),
        name = name,
        buf_len = bin.len(),
        pos_off = pos_off,
        pos_len = pos_len,
        norm_off = norm_off,
        norm_len = norm_len,
        idx_off = idx_off,
        idx_len = idx_len,
        vcount = pos.len(),
        icount = idx.len(),
        min0 = min_p[0],
        min1 = min_p[1],
        min2 = min_p[2],
        max0 = max_p[0],
        max1 = max_p[1],
        max2 = max_p[2],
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

fn build_raw_box_glb(path: &Path) {
    // 6 split faces (4 verts, 2 tris each) -> 90 deg sharp edges, watertight across positions
    let h = 0.4f32;
    let cy = 0.4f32;
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        (
            [0., 0., 1.],
            [
                [-h, cy - h, h],
                [h, cy - h, h],
                [h, cy + h, h],
                [-h, cy + h, h],
            ],
        ),
        (
            [0., 0., -1.],
            [
                [h, cy - h, -h],
                [-h, cy - h, -h],
                [-h, cy + h, -h],
                [h, cy + h, -h],
            ],
        ),
        (
            [1., 0., 0.],
            [
                [h, cy - h, h],
                [h, cy - h, -h],
                [h, cy + h, -h],
                [h, cy + h, h],
            ],
        ),
        (
            [-1., 0., 0.],
            [
                [-h, cy - h, -h],
                [-h, cy - h, h],
                [-h, cy + h, h],
                [-h, cy + h, -h],
            ],
        ),
        (
            [0., 1., 0.],
            [
                [-h, cy + h, h],
                [h, cy + h, h],
                [h, cy + h, -h],
                [-h, cy + h, -h],
            ],
        ),
        (
            [0., -1., 0.],
            [
                [-h, cy - h, -h],
                [h, cy - h, -h],
                [h, cy - h, h],
                [-h, cy - h, h],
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
    write_glb(path, "raw_box", &pos, &norm, &idx);
}

fn build_beveled_box_glb(path: &Path) {
    // Subdivided cube projected onto rounded-box SDF (core [-0.30, 0.30], fillet r=0.10).
    // Interior of faces stays planar (0 deg); edges sweep smoothly across multiple narrow strips <= 22.5 deg.
    let n = 14usize;
    let half_outer = 0.40f64;
    let core = 0.28f64;
    let radius = 0.12f64;
    let cy = 0.40f64;

    let mut vert_map: BTreeMap<[i32; 3], u32> = BTreeMap::new();
    let mut pos: Vec<[f32; 3]> = Vec::new();
    let mut norm: Vec<[f32; 3]> = Vec::new();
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
            grid[0] * half_outer,
            grid[1] * half_outer,
            grid[2] * half_outer,
        ];
        let c = [
            q[0].clamp(-core, core),
            q[1].clamp(-core, core),
            q[2].clamp(-core, core),
        ];
        let d = [q[0] - c[0], q[1] - c[1], q[2] - c[2]];
        let dl = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let (p, nv) = if dl > 1e-8 {
            let un = [d[0] / dl, d[1] / dl, d[2] / dl];
            (
                [
                    c[0] + un[0] * radius,
                    c[1] + un[1] * radius + cy,
                    c[2] + un[2] * radius,
                ],
                un,
            )
        } else {
            ([q[0], q[1] + cy, q[2]], face_n)
        };
        let id = pos.len() as u32;
        pos.push([p[0] as f32, p[1] as f32, p[2] as f32]);
        norm.push([nv[0] as f32, nv[1] as f32, nv[2] as f32]);
        vert_map.insert(key, id);
        id
    };

    let mut idx = Vec::new();
    // 6 cube faces with outward tangent axes u_ax, v_ax such that u_ax x v_ax = face_n
    let face_defs: [([f64; 3], [f64; 3], [f64; 3]); 6] = [
        ([0., 0., 1.], [1., 0., 0.], [0., 1., 0.]),
        ([0., 0., -1.], [-1., 0., 0.], [0., 1., 0.]),
        ([1., 0., 0.], [0., 0., -1.], [0., 1., 0.]),
        ([-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]),
        ([0., 1., 0.], [1., 0., 0.], [0., 0., -1.]),
        ([0., -1., 0.], [1., 0., 0.], [0., 0., 1.]),
    ];

    for (fn_v, u_ax, v_ax) in face_defs {
        let mut grid_ids = vec![vec![0u32; n + 1]; n + 1];
        for j in 0..=n {
            let tv = -1.0 + 2.0 * (j as f64 / n as f64);
            for i in 0..=n {
                let tu = -1.0 + 2.0 * (i as f64 / n as f64);
                let g = [
                    fn_v[0] + u_ax[0] * tu + v_ax[0] * tv,
                    fn_v[1] + u_ax[1] * tu + v_ax[1] * tv,
                    fn_v[2] + u_ax[2] * tu + v_ax[2] * tv,
                ];
                grid_ids[j][i] = add_vert(g, fn_v);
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
    write_glb(path, "beveled_box", &pos, &norm, &idx);
}

fn build_pillar_glb(path: &Path, middle_bulge: f64) {
    let segs = 24usize;
    let rings = 21usize; // y from 0.0 to 1.0 in 0.05 steps
    let mut pos = Vec::new();
    let mut norm = Vec::new();
    let mut idx = Vec::new();

    for r in 0..rings {
        let y = r as f64 / (rings - 1) as f64;
        let rad = if middle_bulge > 0.0 && (0.35..=0.65).contains(&y) {
            0.20 * (1.0 + middle_bulge)
        } else {
            0.20
        };
        for s in 0..segs {
            let ang = 2.0 * std::f64::consts::PI * (s as f64 / segs as f64);
            let (sa, ca) = ang.sin_cos();
            pos.push([(rad * ca) as f32, y as f32, (rad * sa) as f32]);
            norm.push([ca as f32, 0.0, sa as f32]);
        }
    }
    for r in 0..rings - 1 {
        for s in 0..segs {
            let s1 = (s + 1) % segs;
            let a = (r * segs + s) as u32;
            let b = (r * segs + s1) as u32;
            let c = ((r + 1) * segs + s1) as u32;
            let d = ((r + 1) * segs + s) as u32;
            // Outer CCW when viewed from outside (+X/+Z): (a, d, c), (a, c, b)
            idx.extend_from_slice(&[a, d, c, a, c, b]);
        }
    }
    // Bottom cap (y = 0)
    let bot_c = pos.len() as u32;
    pos.push([0.0, 0.0, 0.0]);
    norm.push([0.0, -1.0, 0.0]);
    for s in 0..segs {
        let s1 = (s + 1) % segs;
        idx.extend_from_slice(&[bot_c, s as u32, s1 as u32]);
    }
    // Top cap (y = 1)
    let top_c = pos.len() as u32;
    pos.push([0.0, 1.0, 0.0]);
    norm.push([0.0, 1.0, 0.0]);
    let top_ring = ((rings - 1) * segs) as u32;
    for s in 0..segs {
        let s1 = (s + 1) % segs;
        idx.extend_from_slice(&[top_c, top_ring + s1 as u32, top_ring + s as u32]);
    }
    write_glb(path, "pillar", &pos, &norm, &idx);
}

fn run_formframe(args: &[&str], stdin_json: Option<&str>, threads: Option<&str>) -> Val {
    let bin = common::bin();
    let mut cmd = Command::new(bin);
    cmd.args(args);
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

fn decode_png_rgb(path: &Path) -> (usize, usize, Vec<u8>) {
    let mut child = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args(["-f", "image2pipe", "-c:v", "pam", "pipe:1"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pam = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut pam).unwrap();
    let st = child.wait().unwrap();
    assert!(st.success(), "ffmpeg failed decoding {}", path.display());
    let hdr_end = pam.windows(7).position(|w| w == b"ENDHDR\n").unwrap() + 7;
    let hdr = std::str::from_utf8(&pam[..hdr_end]).unwrap();
    let mut w = 0usize;
    let mut h = 0usize;
    let mut depth = 0usize;
    for line in hdr.lines() {
        if let Some(v) = line.strip_prefix("WIDTH ") {
            w = v.trim().parse().unwrap();
        } else if let Some(v) = line.strip_prefix("HEIGHT ") {
            h = v.trim().parse().unwrap();
        } else if let Some(v) = line.strip_prefix("DEPTH ") {
            depth = v.trim().parse().unwrap();
        }
    }
    let raw = &pam[hdr_end..];
    if depth == 3 {
        (w, h, raw.to_vec())
    } else if depth == 4 {
        let mut rgb = Vec::with_capacity(w * h * 3);
        for px in raw.chunks_exact(4) {
            rgb.extend_from_slice(&px[..3]);
        }
        (w, h, rgb)
    } else {
        panic!("unexpected PAM depth {depth}");
    }
}

#[test]
fn mesh_qa_raw_box_vs_beveled_and_compact() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("formframe_stage1_mesh_qa_{}", std::process::id())),
    );
    let raw_glb = dir.join("raw_box.glb");
    let bevel_glb = dir.join("beveled_box.glb");
    build_raw_box_glb(&raw_glb);
    build_beveled_box_glb(&bevel_glb);

    let raw_req = format!(
        r#"{{"op":"mesh-qa","model":"{}","stage":3,"style":"hard_surface"}}"#,
        raw_glb.to_string_lossy().replace('\\', "\\\\")
    );
    let raw_env = run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&raw_req),
        None,
    );
    let raw_res = raw_env.get("result");
    assert_eq!(raw_res.get("ok").as_bool(), true);
    assert_eq!(raw_res.get("passed").as_bool(), false);
    assert!(
        raw_res.get("edge_finish").get("razor_edge_ratio").as_f64() > 0.4,
        "expected high razor_edge_ratio on sharp box, got {:?}",
        raw_res.get("edge_finish")
    );
    let gate = raw_res.get("gate");
    assert_eq!(gate.get("passed").as_bool(), false);
    assert!(
        gate.get("failed_checks")
            .as_arr()
            .iter()
            .any(|v| v.as_str() == "RAZOR_EDGES"),
        "expected RAZOR_EDGES in failed_checks, got {gate:?}"
    );
    assert!(
        !gate.get("suggested_patches").as_arr().is_empty(),
        "expected suggested_patches on failed raw box"
    );

    let bev_req = format!(
        r#"{{"op":"mesh-qa","model":"{}","stage":3,"style":"hard_surface"}}"#,
        bevel_glb.to_string_lossy().replace('\\', "\\\\")
    );
    let bev_env = run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&bev_req),
        None,
    );
    let bev_res = bev_env.get("result");
    assert_eq!(
        bev_res.get("passed").as_bool(),
        true,
        "beveled res: {bev_res:?}"
    );
    assert_eq!(bev_res.get("topology").get("watertight").as_bool(), true);
    assert!(
        bev_res.get("edge_finish").get("razor_edge_ratio").as_f64() < 0.05,
        "expected razor_edge_ratio < 0.05 on beveled box, got {:?}",
        bev_res.get("edge_finish")
    );

    // Compact CLI test via `--compact`
    let compact_job = dir.join("compact_job.json");
    fs::write(&compact_job, &bev_req).unwrap();
    let c_env = run_formframe(
        &[
            "mesh-qa",
            "--standalone",
            "--compact",
            "--json",
            compact_job.to_str().unwrap(),
        ],
        None,
        None,
    );
    let c_res = c_env.get("result");
    assert_eq!(c_res.get("passed").as_bool(), true);
    let summary = c_res.get("summary").as_str();
    assert!(
        summary.starts_with("STAGE3=PASS WT=ok RAZOR="),
        "summary={summary}"
    );
    assert!(summary.contains("PINCH=") && summary.contains("SLIVER=") && summary.contains("HIER="));
    // compact keeps the numbers a verdict is fed by and drops the lists
    assert_eq!(c_res.get("topology").get("watertight").as_bool(), true);
    assert_eq!(
        c_res.get("edge_finish").get("worst_razor_spans"),
        &Val::Null,
        "compact pass should omit verbose lists"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn shape_diff_bulged_slice_overlay_and_batch_dag() {
    let dir = common::temp_dir(std::env::temp_dir().join(format!(
        "formframe_stage1_shape_diff_{}",
        std::process::id()
    )));
    let ref_glb = dir.join("pillar_ref.glb");
    let bulged_glb = dir.join("pillar_bulged.glb");
    let ref_png = dir.join("ref.png");
    let overlay_png = dir.join("overlay.png");

    build_pillar_glb(&ref_glb, 0.0);
    build_pillar_glb(&bulged_glb, 0.38);

    // Render transparent front ortho reference of clean pillar
    let shot_req = format!(
        r#"{{"op":"shot","model":"{}","frame":0,"output":"{}","width":256,"height":256,"background":"transparent","camera":{{"projection":"ortho","ortho_scale":1.25,"yaw_deg":0,"pitch_deg":0,"distance":4.0,"target":[0,0.5,0]}}}}"#,
        ref_glb.to_string_lossy().replace('\\', "\\\\"),
        ref_png.to_string_lossy().replace('\\', "\\\\"),
    );
    run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&shot_req),
        None,
    );
    assert!(ref_png.is_file());

    // Diff bulged model against reference
    let diff_req = format!(
        r#"{{"op":"shape-diff","model":"{}","reference":"{}","auto_align":true,"axis":"y","slices":10,"output_overlay":"{}"}}"#,
        bulged_glb.to_string_lossy().replace('\\', "\\\\"),
        ref_png.to_string_lossy().replace('\\', "\\\\"),
        overlay_png.to_string_lossy().replace('\\', "\\\\"),
    );
    let diff_env = run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&diff_req),
        None,
    );
    let res = diff_env.get("result");
    assert_eq!(res.get("ok").as_bool(), true);
    assert_eq!(res.get("passed"), &Val::Null, "no thresholds, no verdict");
    assert!(res.get("silhouette_iou").as_f64() < 0.95);
    assert!(res.get("slice_width_err_pct").as_f64() > 20.0);

    let slices = res.get("slice_errors").as_arr();
    assert!(!slices.is_empty());
    let mut mid_caught = false;
    let mut ends_ok = true;
    for s in slices {
        let span = s.get("span").as_arr();
        let mid_y = 0.5 * (span[0].as_f64() + span[1].as_f64());
        let w_err = s.get("width_err_pct").as_f64();
        if (0.38..=0.62).contains(&mid_y) {
            assert!(
                w_err > 20.0,
                "expected mid slice ({mid_y:.2}) width_err_pct > 20%, got {w_err}"
            );
            mid_caught = true;
        } else if mid_y < 0.25 || mid_y > 0.75 {
            if w_err.abs() >= 8.0 {
                ends_ok = false;
            }
        }
    }
    assert!(
        mid_caught,
        "expected slices in [0.38..=0.62] to catch bulge"
    );
    assert!(ends_ok, "expected end slices to match within 8%");

    // Verify PNG header & Red excess + Green matching contour pixels in output_overlay
    let raw_png = fs::read(&overlay_png).unwrap();
    assert_eq!(&raw_png[..8], b"\x89PNG\r\n\x1a\n");
    let (_, _, rgb) = decode_png_rgb(&overlay_png);
    let red_excess = rgb
        .chunks_exact(3)
        .filter(|p| p[0] > 200 && p[1] < 80 && p[2] < 80)
        .count();
    let green_contour = rgb
        .chunks_exact(3)
        .filter(|p| p[1] > 180 && p[0] < 80)
        .count();
    assert!(
        red_excess > 20,
        "expected Red excess volume pixels in overlay, found {red_excess}"
    );
    assert!(
        green_contour > 20,
        "expected Green contour pixels in overlay, found {green_contour}"
    );

    // Test compact flag
    let diff_compact = format!(
        r#"{{"op":"shape-diff","model":"{}","reference":"{}","auto_align":true,"axis":"y","slices":10,"compact":true,"thresholds":{{"silhouette_iou":0.9,"contour_chamfer_px":4,"aspect_ratio_err_pct":5,"slice_width_err_pct":8}}}}"#,
        bulged_glb.to_string_lossy().replace('\\', "\\\\"),
        ref_png.to_string_lossy().replace('\\', "\\\\"),
    );
    let c_env = run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&diff_compact),
        None,
    );
    let c_res = c_env.get("result");
    assert_eq!(c_res.get("passed").as_bool(), false);
    assert!(c_res.get("summary").as_str().starts_with("SHAPE_DIFF=FAIL"));
    let patches = c_res.get("suggested_patches").as_arr();
    assert!(!patches.is_empty() && patches.len() <= 3, "{patches:?}");

    // Test Batch DAG wiring (`shot` -> `mesh-qa` + `shape-diff` via @id)
    let batch_root = dir.join("batch_out");
    let batch_req = format!(
        r#"{{
            "op": "batch",
            "root_dir": "{}",
            "actions": [{{
                "name": "stage1_qa",
                "version": "v1",
                "steps": [
                    {{
                        "id": "ref_render",
                        "op": "shot",
                        "model": "{}",
                        "frame": 0,
                        "width": 192,
                        "height": 192,
                        "background": "transparent",
                        "camera": {{"projection":"ortho","ortho_scale":1.25,"yaw_deg":0,"pitch_deg":0,"distance":4.0,"target":[0,0.5,0]}}
                    }},
                    {{
                        "id": "qa",
                        "op": "mesh-qa",
                        "model": "{}",
                        "stage": 2,
                        "compact": true
                    }},
                    {{
                        "id": "sdiff",
                        "op": "shape-diff",
                        "model": "{}",
                        "reference": "@ref_render",
                        "axis": "y",
                        "slices": 8,
                        "compact": true
                    }}
                ]
            }}]
        }}"#,
        batch_root.to_string_lossy().replace('\\', "\\\\"),
        ref_glb.to_string_lossy().replace('\\', "\\\\"),
        bulged_glb.to_string_lossy().replace('\\', "\\\\"),
        bulged_glb.to_string_lossy().replace('\\', "\\\\"),
    );
    let b_env = run_formframe(
        &["batch", "--standalone", "--json", "-"],
        Some(&batch_req),
        None,
    );
    let b_res = b_env.get("result");
    let steps = b_res.get("actions").as_arr()[0].get("steps").as_arr();
    let find_step = |id: &str| {
        steps
            .iter()
            .find(|s| s.get("id").as_str() == id)
            .expect("step present")
    };
    assert_eq!(find_step("qa").get("status").as_str(), "executed");
    assert_eq!(find_step("sdiff").get("status").as_str(), "executed");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn diagnostic_passes_determinism_gpu_fallback_and_start() {
    let dir = common::temp_dir(std::env::temp_dir().join(format!(
        "formframe_stage1_diag_passes_{}",
        std::process::id()
    )));
    let bevel_glb = dir.join("beveled.glb");
    build_beveled_box_glb(&bevel_glb);

    let out_1t = dir.join("out_1t.png");
    let out_4t = dir.join("out_4t.png");

    let make_shot = |out_p: &Path, renderer: &str| {
        format!(
            r#"{{
                "op": "shot",
                "model": "{}",
                "frame": 0,
                "width": 256,
                "height": 256,
                "renderer": "{renderer}",
                "look_preset": "modeling_catchlight",
                "passes": ["rgb", "zebra", "curvature"],
                "output": "{}"
            }}"#,
            bevel_glb.to_string_lossy().replace('\\', "\\\\"),
            out_p.to_string_lossy().replace('\\', "\\\\"),
        )
    };

    let env1 = run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&make_shot(&out_1t, "cpu")),
        Some("1"),
    );
    let env4 = run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&make_shot(&out_4t, "cpu")),
        Some("4"),
    );
    let r1 = env1.get("result");
    let r4 = env4.get("result");

    let outs1 = r1.get("outputs").as_arr();
    let outs4 = r4.get("outputs").as_arr();
    assert_eq!(outs1.len(), 3);
    assert_eq!(outs4.len(), 3);

    for idx in 0..3 {
        let p1 = Path::new(outs1[idx].as_str());
        let p4 = Path::new(outs4[idx].as_str());
        let b1 = fs::read(p1).unwrap();
        let b4 = fs::read(p4).unwrap();
        assert_eq!(
            b1, b4,
            "1-thread vs 4-thread PNG bytes must match bit-for-bit on pass {idx}"
        );
    }

    // Check zebra contrast and curvature neutral/colored pixels
    let (_, _, zebra_rgb) = decode_png_rgb(Path::new(outs1[1].as_str()));
    let zebra_bright = zebra_rgb.chunks_exact(3).filter(|p| p[0] > 200).count();
    let zebra_dark = zebra_rgb
        .chunks_exact(3)
        .filter(|p| p[0] < 60 && p[1] < 60)
        .count();
    assert!(
        zebra_bright > 100 && zebra_dark > 100,
        "zebra pass must show dark & bright stripes"
    );

    let (_, _, curv_rgb) = decode_png_rgb(Path::new(outs1[2].as_str()));
    let curv_neutral = curv_rgb
        .chunks_exact(3)
        .filter(|p| {
            (p[0] as i32 - 128).abs() <= 10
                && (p[1] as i32 - 128).abs() <= 10
                && (p[2] as i32 - 128).abs() <= 10
        })
        .count();
    let curv_warm_bevel = curv_rgb
        .chunks_exact(3)
        .filter(|p| p[0] as i32 - p[2] as i32 > 40)
        .count();
    assert!(
        curv_neutral > 100,
        "curvature pass must show neutral gray flat areas"
    );
    assert!(
        curv_warm_bevel > 50,
        "curvature pass must highlight smooth convex bevels"
    );

    // Verify --renderer auto and --renderer gpu fall back cleanly without error
    let out_auto = dir.join("out_auto.png");
    let env_auto = run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&make_shot(&out_auto, "auto")),
        None,
    );
    let r_auto = env_auto.get("result");
    assert_eq!(r_auto.get("renderer").as_str(), "cpu");
    assert!(Path::new(r_auto.get("outputs").as_arr()[1].as_str()).is_file());

    let out_gpu = dir.join("out_gpu.png");
    let env_gpu = run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&make_shot(&out_gpu, "gpu")),
        None,
    );
    let r_gpu = env_gpu.get("result");
    assert_eq!(r_gpu.get("renderer").as_str(), "cpu");
    assert!(Path::new(r_gpu.get("outputs").as_arr()[2].as_str()).is_file());

    // Verify `start` with passes: ["zebra"] and modeling_catchlight
    let start_png = dir.join("start_zebra.png");
    let start_cam = dir.join("start_cams.json");
    let start_req = format!(
        r#"{{
            "op": "start",
            "model": "{}",
            "output": "{}",
            "cameras": "{}",
            "size": 128,
            "look_preset": "modeling_catchlight",
            "passes": ["zebra"]
        }}"#,
        bevel_glb.to_string_lossy().replace('\\', "\\\\"),
        start_png.to_string_lossy().replace('\\', "\\\\"),
        start_cam.to_string_lossy().replace('\\', "\\\\"),
    );
    let s_env = run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&start_req),
        None,
    );
    let s_res = s_env.get("result");
    assert!(start_png.is_file());
    assert_eq!(s_res.get("passes").as_arr().len(), 1);
    let calibration = fs::read(&start_cam).unwrap();
    let single = start_req
        .replace("start_zebra.png", "single.png")
        .replace("start_cams.json", "single.json");
    run_formframe(
        &["submit", "--standalone", "--json", "-"],
        Some(&single),
        Some("1"),
    );
    assert_eq!(
        fs::read(start_png).unwrap(),
        fs::read(dir.join("single.png")).unwrap()
    );
    assert_eq!(calibration, fs::read(dir.join("single.json")).unwrap());
    let conflict = start_req.replace("start_zebra.png", "uncommitted.png");
    let rejected = common::run_cli(
        &["submit", "--standalone", "--threads", "4", "--json", "-"],
        Some(&conflict),
        Some(&dir),
    );
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stdout).contains("already exists"));
    assert!(!dir.join("uncommitted.png").exists());
    assert_eq!(calibration, fs::read(start_cam).unwrap());
    assert!(!fs::read_dir(&dir).unwrap().any(|e| {
        e.unwrap()
            .path()
            .extension()
            .is_some_and(|ext| ext == "part")
    }));

    let _ = fs::remove_dir_all(&dir);
}
