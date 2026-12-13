//! Modeling ops after the thin-engine pass: caps that only refused work are gone (a bake size is
//! refused only by its memory estimate), new options default to today's behaviour, and weight
//! transfer reports how far each vertex reached for its donor.
mod common;

use common::{
    TempDir, esc_path,
    glb::{Gltf, PbrMat, SceneGlbBuilder, build_glb, mat4_trans},
    json::{Val, parse_json},
    run_cli,
};
use std::{collections::BTreeSet, fs, path::Path};

fn submit(flags: &[&str], job: &str) -> (bool, Val) {
    let mut args = vec!["submit", "--standalone", "--threads", "1", "--json"];
    args.extend_from_slice(flags);
    args.push("-");
    let out = run_cli(&args, Some(job), None);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.success(), parse_json(&stdout))
}

fn ok(flags: &[&str], job: &str) -> Val {
    let (success, v) = submit(flags, job);
    assert!(success, "formframe failed: {v:?}");
    v
}

/// The `result` object, or the response itself when it has none.
fn result(v: &Val) -> &Val {
    match v.get("result") {
        Val::Null => v,
        r => r,
    }
}

fn keys(v: &Val) -> BTreeSet<&str> {
    v.as_obj().keys().map(String::as_str).collect()
}

fn write_box(path: &Path, size: f32) {
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0; 3],
        [size; 3],
        &PbrMat::new("body", [0.7, 0.7, 0.7], 0.0, 0.5),
    );
    fs::write(path, b.build()).unwrap();
}

fn write_sphere(path: &Path) {
    let mut b = SceneGlbBuilder::new();
    b.add_sphere(
        [0.0; 3],
        0.5,
        12,
        16,
        &PbrMat::new("body", [0.7, 0.7, 0.7], 0.0, 0.5),
    );
    fs::write(path, b.build()).unwrap();
}

/// A box [-0.5, 0.5]^3 (its 8 corners) weighted 1.0 to the joint `root` at the origin.
fn write_skinned_box(path: &Path) {
    let mut g = Gltf {
        bin: Vec::new(),
        bvs: Vec::new(),
        accs: Vec::new(),
    };
    let mesh = g.mesh([-0.5; 3], [0.5; 3], Some(0));
    let ibm = g.f32s(&mat4_trans([0.0; 3]), "MAT4", 1, None);
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,1]}}],"nodes":[{{"name":"body","mesh":0,"skin":0}},{{"name":"root"}}],"skins":[{{"joints":[1],"inverseBindMatrices":{ibm}}}],"meshes":[{mesh}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(",")
    );
    fs::write(path, build_glb(&doc, &g.bin)).unwrap();
}

#[test]
fn uv_only_retopology_keeps_authored_normals_at_each_corner() {
    let tmp = TempDir::new("thin_m3_uv_normals");
    let src = tmp.path().join("box.glb");
    let dst = tmp.path().join("atlas.glb");
    write_skinned_box(&src);
    ok(
        &[],
        &format!(
            r#"{{"op":"retopo","model":"{}","output":"{}","ratio":1,"unwrap_uv":true,"smooth_iters":0,"purify_slivers":false}}"#,
            esc_path(&src),
            esc_path(&dst)
        ),
    );
    let corners = |path: &Path| {
        let model = formframe::Model::load(path).unwrap();
        let mesh = &model.meshes[0];
        mesh.triangles
            .iter()
            .flatten()
            .map(|&i| (mesh.verts[i].a(), mesh.normals[i].a()))
            .collect::<Vec<_>>()
    };
    let expected = corners(&src);
    assert_eq!(expected.len(), 36);
    assert_eq!(corners(&dst), expected);
}

#[test]
fn bake_size_past_the_old_cap_plans_and_only_memory_refuses_a_size() {
    let tmp = TempDir::new("thin_m3_bake_size");
    let dir = tmp.path();
    let glb = dir.join("box.glb");
    write_box(&glb, 0.6);
    let job = |size: usize| {
        format!(
            r#"{{"op":"bake-maps","high":"{g}","low":"{g}","output":"{o}","size":{size}}}"#,
            g = esc_path(&glb),
            o = esc_path(&dir.join("baked.glb")),
        )
    };
    let plan = ok(&["--dry-run"], &job(4096));
    let r = result(&plan);
    assert_eq!(r.get("status").as_str(), "planned", "{plan:?}");
    assert_eq!(
        r.get("cost").get("bake_maps").get("texels").as_f64(),
        4096.0 * 4096.0,
        "{plan:?}"
    );
    // 65536^2 texels x (3 default maps x 3 B + 1 B mask) is about 43 GB
    let (success, err) = submit(&[], &job(65536));
    assert!(!success, "{err:?}");
    let msg = err.get("error").as_str();
    assert!(
        msg.contains("bake-maps.size: got 65536") && msg.contains("working-memory budget"),
        "{msg}"
    );
    assert!(!dir.join("baked.glb").exists());
}

#[test]
fn retopo_takes_a_ratio_below_the_old_floor() {
    let tmp = TempDir::new("thin_m3_retopo_ratio");
    let dir = tmp.path();
    let sphere = dir.join("sphere.glb");
    write_sphere(&sphere);
    let v = ok(
        &[],
        &format!(
            r#"{{"op":"retopo","model":"{}","output":"{}","ratio":0.02}}"#,
            esc_path(&sphere),
            esc_path(&dir.join("low.glb"))
        ),
    );
    let r = result(&v);
    let before = r.get("faces_before").as_f64();
    assert_eq!(
        r.get("target_faces").as_f64(),
        (before * 0.02).round().max(1.0),
        "{r:?}"
    );
    assert!(dir.join("low.glb").is_file());
}

#[test]
fn default_retopo_and_bake_keep_their_result_keys_and_report_no_adjustment() {
    let tmp = TempDir::new("thin_m3_defaults");
    let dir = tmp.path();
    let sphere = dir.join("sphere.glb");
    write_sphere(&sphere);
    let retopo = |extra: &str, out: &str| {
        format!(
            r#"{{"op":"retopo","model":"{}","output":"{}"{extra}}}"#,
            esc_path(&sphere),
            esc_path(&dir.join(out))
        )
    };
    let v = ok(&[], &retopo("", "a.glb"));
    assert_eq!(v.get("adjusted"), &Val::Null, "{v:?}");
    let mut k = keys(result(&v));
    k.remove("warnings");
    assert_eq!(
        k,
        BTreeSet::from([
            "cost",
            "faces_after",
            "faces_before",
            "mesh_health",
            "mesh_health_before",
            "mode",
            "purify_stats",
            "reduction_pct",
            "skin_preserved",
            "target_faces",
            "target_reached",
            "uv_generated",
            "verts_after",
            "verts_before",
        ])
    );
    // a field the mode does not read is listed and changes nothing
    let w = ok(&[], &retopo(r#","voxel_size":0.1"#, "b.glb"));
    let adjusted = w.get("adjusted").as_arr();
    assert!(
        adjusted
            .iter()
            .any(|a| a.get("field").as_str() == "voxel_size"
                && a.get("why").as_str() == "not_used_by_mode"),
        "{w:?}"
    );
    assert_eq!(result(&w).get("faces_after"), result(&v).get("faces_after"));

    // bake at 16 px (the old floor was 64) onto a UV-unwrapped copy of a box
    let high = dir.join("box.glb");
    write_box(&high, 0.6);
    let low = dir.join("box_low.glb");
    ok(
        &[],
        &format!(
            r#"{{"op":"retopo","model":"{}","output":"{}","ratio":1.0,"unwrap_uv":true}}"#,
            esc_path(&high),
            esc_path(&low)
        ),
    );
    let b = ok(
        &[],
        &format!(
            r#"{{"op":"bake-maps","high":"{}","low":"{}","output":"{}","size":16}}"#,
            esc_path(&high),
            esc_path(&low),
            esc_path(&dir.join("baked.glb"))
        ),
    );
    assert_eq!(b.get("adjusted"), &Val::Null, "{b:?}");
    let r = result(&b);
    assert_eq!(r.get("size").as_f64(), 16.0, "{r:?}");
    let mut k = keys(r);
    k.remove("warnings");
    assert_eq!(
        k,
        BTreeSet::from([
            "bytes_embedded",
            "cost",
            "coverage_pct",
            "edge_wear_applied",
            "maps_baked",
            "png_outputs",
            "size",
        ])
    );
}

#[test]
fn weight_transfer_reports_how_far_vertices_reach_for_donors() {
    let tmp = TempDir::new("thin_m3_transfer");
    let dir = tmp.path();
    let base = dir.join("base.glb");
    write_skinned_box(&base);
    let prop = dir.join("prop.glb");
    write_box(&prop, 0.5);
    let job = |attach: &str, out: &str| {
        format!(
            r#"{{"op":"assemble","model":"{}","attach":[{{"model":"{}"{attach}}}],"output":"{}"}}"#,
            esc_path(&base),
            esc_path(&prop),
            esc_path(&dir.join(out))
        )
    };
    // rigid (the default mode) keeps its keys
    let rigid = ok(&[], &job("", "rigid.glb"));
    assert_eq!(rigid.get("adjusted"), &Val::Null, "{rigid:?}");
    assert_eq!(
        keys(result(&rigid)),
        BTreeSet::from([
            "materials_added",
            "mode_summary",
            "nodes_added",
            "primitives_added",
            "primitives_hidden",
        ])
    );
    // every prop corner (+-0.25)^3 is sqrt(3) x 0.25 from the nearest base corner (+-0.5)^3
    let reach = 0.25 * 3f64.sqrt();
    let near = |v: &Val, key: &str| (result(v).get(key).as_f64() - reach).abs() < 1e-6;
    let one = ok(&[], &job(r#","mode":"weight_transfer""#, "one.glb"));
    assert!(near(&one, "transfer_distance_max"), "{one:?}");
    assert!(near(&one, "transfer_distance_mean"), "{one:?}");
    let blended = ok(
        &[],
        &job(r#","mode":"weight_transfer","neighbors":3"#, "three.glb"),
    );
    assert!(near(&blended, "transfer_distance_max"), "{blended:?}");
    let (success, err) = submit(
        &[],
        &job(r#","mode":"weight_transfer","max_distance":0.1"#, "far.glb"),
    );
    assert!(!success, "{err:?}");
    assert!(
        err.get("error").as_str().contains("attach.0.max_distance"),
        "{err:?}"
    );
    assert!(!dir.join("far.glb").exists());
}
