//! R3-10: every wave-3 workflow template is a request the engine plans as written (`--dry-run`), run on
//! fixtures written under the template's file names (`character.glb` is a rigged box humanoid).
mod common;
use common::{
    TempDir,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_json},
    run_cli, run_cli_checked,
};
use std::{fs, path::Path};

const NEW: [&str; 6] = [
    "space_flyby",
    "gait_shot",
    "vfx_slam",
    "dialogue_scene",
    "physics_throw",
    "end_cutscene",
];

fn append_box(
    verts: &mut Vec<[f32; 3]>,
    tris: &mut Vec<[u16; 3]>,
    lo: [f32; 3],
    hi: [f32; 3],
    segs: usize,
) {
    let ([x0, y0, z0], [x1, y1, z1]) = (lo, hi);
    let base = verts.len() as u16;
    for k in 0..=segs {
        let y = y0 + (y1 - y0) * (k as f32 / segs as f32);
        verts.extend_from_slice(&[[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]]);
    }
    tris.push([base, base + 1, base + 2]);
    tris.push([base, base + 2, base + 3]);
    for k in 0..segs {
        let r0 = base + (k * 4) as u16;
        for e in 0..4u16 {
            let n = (e + 1) % 4;
            tris.push([r0 + e, r0 + 4 + e, r0 + 4 + n]);
            tris.push([r0 + e, r0 + 4 + n, r0 + n]);
        }
    }
    let top = base + (segs * 4) as u16;
    tris.push([top, top + 2, top + 1]);
    tris.push([top, top + 3, top + 2]);
}

/// `character.glb`: box humanoid 1.78 m (torso, head, T-pose arms, legs), auto-rigged.
fn character(dir: &Path) {
    let boxes: [([f32; 3], [f32; 3], usize); 6] = [
        ([-0.18, 0.80, -0.09], [0.18, 1.52, 0.09], 8),
        ([-0.09, 1.52, -0.08], [0.09, 1.78, 0.08], 3),
        ([0.18, 1.34, -0.05], [0.66, 1.48, 0.05], 2),
        ([-0.66, 1.34, -0.05], [-0.18, 1.48, 0.05], 2),
        ([0.04, 0.00, -0.07], [0.16, 0.82, 0.07], 12),
        ([-0.16, 0.00, -0.07], [-0.04, 0.82, 0.07], 12),
    ];
    let (mut verts, mut tris) = (vec![], vec![]);
    for (lo, hi, segs) in boxes {
        append_box(&mut verts, &mut tris, lo, hi, segs);
    }
    let mut bin = Vec::new();
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for v in &verts {
        for k in 0..3 {
            bin.extend_from_slice(&v[k].to_le_bytes());
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
        }
    }
    let pos_len = bin.len();
    for i in tris.iter().flatten() {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    let idx_len = bin.len() - pos_len;
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    fs::write(dir.join("body.bin"), &bin).unwrap();
    let gltf = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"name":"Body","mesh":0}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
        "buffers":[{{"byteLength":{},"uri":"body.bin"}}],
        "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":{pos_len}}},{{"buffer":0,"byteOffset":{pos_len},"byteLength":{idx_len}}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":{},"type":"VEC3","min":{lo:?},"max":{hi:?}}},
        {{"bufferView":1,"componentType":5123,"count":{},"type":"SCALAR"}}]}}"#,
        bin.len(),
        verts.len(),
        tris.len() * 3
    );
    fs::write(dir.join("body.gltf"), gltf).unwrap();
    run_cli_checked(
        dir,
        Some(1),
        r#"{"op":"rig","model":"body.gltf","output":"character.glb","skeleton":"humanoid","voxel_res":40}"#,
    );
}

fn prop(dir: &Path, name: &str, sphere: bool, size: [f32; 3]) {
    let mut b = SceneGlbBuilder::new();
    let mat = PbrMat::new(name, [0.6, 0.55, 0.5], 0., 0.8);
    if sphere {
        b.add_sphere([0., 0., 0.], size[0] / 2., 24, 48, &mat);
    } else {
        b.add_box([0., size[1] / 2., 0.], size, &mat);
    }
    fs::write(dir.join(format!("{name}.glb")), b.build()).unwrap();
}

#[test]
fn every_new_template_is_planned_as_written() {
    let dir = TempDir::new("r3_10_templates");
    character(dir.path());
    prop(dir.path(), "planet", true, [2., 2., 2.]);
    prop(dir.path(), "rock", false, [0.2, 0.2, 0.2]);
    prop(dir.path(), "charm", false, [0.06, 0.1, 0.01]);
    prop(dir.path(), "wall", false, [4., 2.5, 0.4]);
    // end_cutscene uses screen shaders. A shared daemon can be pinned to CPU.
    let daemon = common::TestDaemon::start(None);
    for name in NEW {
        let out = run_cli(&["tool", "template", name, "--json"], None, None);
        assert!(out.status.success(), "tool template {name}");
        // the rigged fixture has no clips: the template's `action` clip is the one name not written under it
        let job = String::from_utf8(out.stdout)
            .unwrap()
            .replace(r#""clip":"action","#, "")
            .replace(r#""clip": "action","#, "");
        let out = daemon.submit_with(&job, Some(dir.path()), &["--dry-run"]);
        let reply = parse_json(&String::from_utf8_lossy(&out.stdout));
        assert!(out.status.success(), "{name}: {reply:?}");
        assert_eq!(reply.get("error"), &Val::Null, "{name}: {reply:?}");
    }
}
