mod common;

use common::{
    TempDir, esc_path,
    glb::{build_glb, mat4_trans, push_f32, push_pad4, push_u16},
    json::{Val, parse_json},
    run_cli,
};
use std::{fs, path::Path};

fn run_job(job: &str) -> (String, Val) {
    let out = run_cli(&["submit", "--standalone", "--json", "-"], Some(job), None);
    let stdout = String::from_utf8(out.stdout).expect("utf8 stdout");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(0),
        "job failed:\nstdout={stdout}\nstderr={stderr}\njob={job}"
    );
    let parsed = parse_json(&stdout);
    assert_eq!(
        parsed.get("error"),
        &Val::Null,
        "unexpected error in job:\nstdout={stdout}\njob={job}"
    );
    (stdout, parsed)
}

fn affordances_vec(res: &Val) -> Vec<String> {
    let aff = res.get("affordances");
    if aff == &Val::Null {
        return Vec::new();
    }
    let arr = aff.as_arr();
    assert!(arr.len() <= 4, "affordances exceeds max len 4: {arr:?}");
    let wire = format!(
        r#","affordances":[{}]"#,
        arr.iter()
            .map(|v| format!("\"{}\"", v.as_str()))
            .collect::<Vec<_>>()
            .join(",")
    );
    eprintln!("affordances ({} B): {wire}", wire.len());
    assert!(
        wire.len() <= 120,
        "affordances wire exceeds 120 B ({} B): {wire}",
        wire.len()
    );
    arr.iter().map(|v| v.as_str().to_owned()).collect()
}

/// Suggested for a static opaque model, but only where a photoreal worker exists.
fn photoreal() -> Vec<&'static str> {
    if cfg!(any(windows, target_os = "macos")) {
        vec!["shot --photoreal on"]
    } else {
        Vec::new()
    }
}

fn assert_no_affordances(res: &Val, ctx: &str) {
    assert!(
        !res.as_obj().contains_key("affordances"),
        "expected 'affordances' key omitted for {ctx}, got {:?}",
        res.get("affordances")
    );
}

fn append_bv(bin: &mut Vec<u8>, bvs: &mut Vec<String>, data: &[u8]) -> usize {
    let off = bin.len();
    bin.extend_from_slice(data);
    push_pad4(bin);
    let id = bvs.len();
    bvs.push(format!(
        r#"{{"buffer":0,"byteOffset":{off},"byteLength":{}}}"#,
        data.len()
    ));
    id
}

fn make_box_mesh(
    bin: &mut Vec<u8>,
    bvs: &mut Vec<String>,
    accs: &mut Vec<String>,
    lo: [f32; 3],
    hi: [f32; 3],
) -> (usize, usize) {
    let verts: [[f32; 3]; 8] = [
        [lo[0], lo[1], lo[2]],
        [hi[0], lo[1], lo[2]],
        [hi[0], hi[1], lo[2]],
        [lo[0], hi[1], lo[2]],
        [lo[0], lo[1], hi[2]],
        [hi[0], lo[1], hi[2]],
        [hi[0], hi[1], hi[2]],
        [lo[0], hi[1], hi[2]],
    ];
    let tris: [u16; 36] = [
        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 3, 7, 6, 3, 6, 2, 0, 4, 7, 0, 7, 3,
        1, 2, 6, 1, 6, 5,
    ];
    let mut pb = Vec::new();
    for v in verts {
        push_f32(&mut pb, &v);
    }
    let pbv = append_bv(bin, bvs, &pb);
    let pacc = accs.len();
    accs.push(format!(
        r#"{{"bufferView":{pbv},"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}}"#,
        lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]
    ));
    let mut ib = Vec::new();
    push_u16(&mut ib, &tris);
    let ibv = append_bv(bin, bvs, &ib);
    let iacc = accs.len();
    accs.push(format!(
        r#"{{"bufferView":{ibv},"componentType":5123,"count":36,"type":"SCALAR"}}"#
    ));
    (pacc, iacc)
}

fn write_static_glb(
    path: &Path,
    node_name: &str,
    extra_nodes: &[&str],
    mat_json: Option<&str>,
    shell_mask: bool,
    animated: bool,
) {
    let mut bin = Vec::new();
    let mut bvs = Vec::new();
    let mut accs = Vec::new();
    let (pacc, iacc) = make_box_mesh(
        &mut bin,
        &mut bvs,
        &mut accs,
        [-0.25, 0.0, -0.25],
        [0.25, 1.0, 0.25],
    );
    let mut attrs = format!(r#""POSITION":{pacc}"#);
    if shell_mask {
        let mut mb = Vec::new();
        for _ in 0..8 {
            push_f32(&mut mb, &[1.0, 0.5, 0.0, 1.0]);
        }
        let mbv = append_bv(&mut bin, &mut bvs, &mb);
        let macc = accs.len();
        accs.push(format!(
            r#"{{"bufferView":{mbv},"componentType":5126,"count":8,"type":"VEC4"}}"#
        ));
        attrs.push_str(&format!(r#","_SHELL_MASK":{macc}"#));
    }
    let mat_field = mat_json.map(|_| r#","material":0"#).unwrap_or("");
    let materials = mat_json
        .map(|m| format!(r#","materials":[{m}]"#))
        .unwrap_or_default();

    let mut nodes = vec![format!(r#"{{"name":"{node_name}","mesh":0}}"#)];
    for &en in extra_nodes {
        nodes.push(format!(r#"{{"name":"{en}"}}"#));
    }
    let scene_nodes = (0..nodes.len())
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");

    let anims = if animated {
        let mut tb = Vec::new();
        push_f32(&mut tb, &[0.0, 1.0]);
        let tbv = append_bv(&mut bin, &mut bvs, &tb);
        let tacc = accs.len();
        accs.push(format!(
            r#"{{"bufferView":{tbv},"componentType":5126,"count":2,"type":"SCALAR","min":[0.0],"max":[1.0]}}"#
        ));
        let mut vb = Vec::new();
        push_f32(&mut vb, &[0.0, 0.0, 0.0, 0.0, 0.5, 0.0]);
        let vbv = append_bv(&mut bin, &mut bvs, &vb);
        let vacc = accs.len();
        accs.push(format!(
            r#"{{"bufferView":{vbv},"componentType":5126,"count":2,"type":"VEC3"}}"#
        ));
        format!(
            r#","animations":[{{"name":"move","samplers":[{{"input":{tacc},"output":{vacc},"interpolation":"LINEAR"}}],"channels":[{{"sampler":0,"target":{{"node":0,"path":"translation"}}}}]}}]"#
        )
    } else {
        String::new()
    };

    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}],"meshes":[{{"name":"{node_name}_mesh","primitives":[{{"attributes":{{{attrs}}},"indices":{iacc}{mat_field}}}]}}],"nodes":[{}],"scene":0,"scenes":[{{"nodes":[{scene_nodes}]}}]{materials}{anims}}}"#,
        bin.len(),
        bvs.join(","),
        accs.join(","),
        nodes.join(",")
    );
    fs::write(path, build_glb(&json, &bin)).unwrap();
}

fn write_skinned_glb(
    path: &Path,
    bone_names: &[&str],
    mesh_name: &str,
    mat_json: Option<&str>,
    animated: bool,
    popping: bool,
    foot_slide: bool,
) {
    let mut bin = Vec::new();
    let mut bvs = Vec::new();
    let mut accs = Vec::new();
    let (pacc, iacc) = make_box_mesh(
        &mut bin,
        &mut bvs,
        &mut accs,
        [-0.25, 0.0, -0.25],
        [0.25, 1.7, 0.25],
    );

    let mut jb = Vec::new();
    for _ in 0..8 {
        push_u16(&mut jb, &[0, 0, 0, 0]);
    }
    let jbv = append_bv(&mut bin, &mut bvs, &jb);
    let jacc = accs.len();
    accs.push(format!(
        r#"{{"bufferView":{jbv},"componentType":5123,"count":8,"type":"VEC4"}}"#
    ));
    let mut wb = Vec::new();
    for _ in 0..8 {
        push_f32(&mut wb, &[1.0, 0.0, 0.0, 0.0]);
    }
    let wbv = append_bv(&mut bin, &mut bvs, &wb);
    let wacc = accs.len();
    accs.push(format!(
        r#"{{"bufferView":{wbv},"componentType":5126,"count":8,"type":"VEC4"}}"#
    ));

    let mut ibmb = Vec::new();
    for i in 0..bone_names.len() {
        push_f32(&mut ibmb, &mat4_trans([0.0, -(i as f32 * 0.4), 0.0]));
    }
    let ibmbv = append_bv(&mut bin, &mut bvs, &ibmb);
    let ibmacc = accs.len();
    accs.push(format!(
        r#"{{"bufferView":{ibmbv},"componentType":5126,"count":{},"type":"MAT4"}}"#,
        bone_names.len()
    ));

    let mut nodes = Vec::new();
    let joint_indices: Vec<usize> = (1..=bone_names.len()).collect();
    nodes.push(format!(r#"{{"name":"{mesh_name}","mesh":0,"skin":0}}"#));
    for (i, &bn) in bone_names.iter().enumerate() {
        let child = if i + 1 < bone_names.len() {
            format!(r#","children":[{}]"#, i + 2)
        } else {
            String::new()
        };
        let ty = if i == 0 { 0.0 } else { 0.4 };
        nodes.push(format!(
            r#"{{"name":"{bn}","translation":[0.0,{ty},0.0]{child}}}"#
        ));
    }
    let joints_json = joint_indices
        .iter()
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let mat_field = mat_json.map(|_| r#","material":0"#).unwrap_or("");
    let materials = mat_json
        .map(|m| format!(r#","materials":[{m}]"#))
        .unwrap_or_default();

    let anims = if animated {
        let n_frames = 10usize;
        let times: Vec<f32> = (0..n_frames).map(|i| i as f32 / 30.0).collect();
        let mut tb = Vec::new();
        push_f32(&mut tb, &times);
        let tbv = append_bv(&mut bin, &mut bvs, &tb);
        let tacc = accs.len();
        accs.push(format!(
            r#"{{"bufferView":{tbv},"componentType":5126,"count":{n_frames},"type":"SCALAR","min":[0.0],"max":[{}]}}"#,
            times[n_frames - 1]
        ));

        let mut channels = Vec::new();
        let mut samplers = Vec::new();

        // Root translation (drives foot_slide if requested)
        let mut trb = Vec::new();
        for f in 0..n_frames {
            let x = if foot_slide { f as f32 * 0.15 } else { 0.0 };
            push_f32(&mut trb, &[x, 0.0, 0.0]);
        }
        let trbv = append_bv(&mut bin, &mut bvs, &trb);
        let tracc = accs.len();
        accs.push(format!(
            r#"{{"bufferView":{trbv},"componentType":5126,"count":{n_frames},"type":"VEC3"}}"#
        ));
        samplers.push(format!(
            r#"{{"input":{tacc},"output":{tracc},"interpolation":"LINEAR"}}"#
        ));
        channels.push(r#"{"sampler":0,"target":{"node":1,"path":"translation"}}"#.to_owned());

        // Joint rotation (drives popping if requested)
        if bone_names.len() >= 2 {
            let mut qb = Vec::new();
            for f in 0..n_frames {
                let ang = if popping && f >= 5 { 1.2_f32 } else { 0.0_f32 };
                let s = (ang * 0.5).sin();
                let c = (ang * 0.5).cos();
                push_f32(&mut qb, &[0.0, 0.0, s, c]);
            }
            let qbv = append_bv(&mut bin, &mut bvs, &qb);
            let qacc = accs.len();
            accs.push(format!(
                r#"{{"bufferView":{qbv},"componentType":5126,"count":{n_frames},"type":"VEC4"}}"#
            ));
            samplers.push(format!(
                r#"{{"input":{tacc},"output":{qacc},"interpolation":"LINEAR"}}"#
            ));
            channels.push(r#"{"sampler":1,"target":{"node":2,"path":"rotation"}}"#.to_owned());
        }
        format!(
            r#","animations":[{{"name":"clip","samplers":[{}],"channels":[{}]}}]"#,
            samplers.join(","),
            channels.join(",")
        )
    } else {
        String::new()
    };

    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}],"meshes":[{{"name":"{mesh_name}","primitives":[{{"attributes":{{"POSITION":{pacc},"JOINTS_0":{jacc},"WEIGHTS_0":{wacc}}},"indices":{iacc}{mat_field}}}]}}],"skins":[{{"joints":[{joints_json}],"inverseBindMatrices":{ibmacc},"skeleton":1}}],"nodes":[{}],"scene":0,"scenes":[{{"nodes":[0,1]}}]{materials}{anims}}}"#,
        bin.len(),
        bvs.join(","),
        accs.join(","),
        nodes.join(",")
    );
    fs::write(path, build_glb(&json, &bin)).unwrap();
}

#[test]
fn inspect_static_opaque_suggests_photoreal_and_respects_budget() {
    let dir = TempDir::new("p2_aff_static");
    let glb = dir.path().join("crate.glb");
    write_static_glb(
        &glb,
        "crate",
        &[],
        Some(r#"{"name":"oak","alphaMode":"OPAQUE"}"#),
        false,
        false,
    );
    let (_, reply) = run_job(&format!(
        r#"{{"op":"inspect","model":"{}","compact":true}}"#,
        esc_path(&glb)
    ));
    let aff = affordances_vec(reply.get("result"));
    assert_eq!(aff, photoreal());

    // Non-compact inspect matches
    let (_, full_reply) = run_job(&format!(
        r#"{{"op":"inspect","model":"{}","compact":false}}"#,
        esc_path(&glb)
    ));
    assert_eq!(affordances_vec(full_reply.get("result")), photoreal());
}

#[test]
fn skinned_unanimated_asset_omits_photoreal_and_suggests_keyposes_ik() {
    let dir = TempDir::new("p2_aff_skinned");
    let glb = dir.path().join("body.glb");
    write_skinned_glb(&glb, &["root", "spine"], "body", None, false, false, false);

    let (_, reply) = run_job(&format!(
        r#"{{"op":"inspect","model":"{}","compact":true}}"#,
        esc_path(&glb)
    ));
    let aff = affordances_vec(reply.get("result"));
    assert!(
        !aff.iter().any(|s| s == "shot --photoreal on"),
        "skinned GLB must not suggest photoreal: {aff:?}"
    );
    assert!(
        aff.iter().any(|s| s == "clip-edit:@keyposes_ik"),
        "skinned un-animated GLB should suggest clip-edit:@keyposes_ik: {aff:?}"
    );

    // Rig bind on static mesh emits clip-edit:@keyposes_ik and never photoreal
    let static_glb = dir.path().join("static_box.glb");
    let rigged_out = dir.path().join("rigged_out.glb");
    write_static_glb(&static_glb, "body", &[], None, false, false);
    let (_, rig_reply) = run_job(&format!(
        r#"{{"op":"rig","model":"{}","output":"{}","skeleton":"humanoid"}}"#,
        esc_path(&static_glb),
        esc_path(&rigged_out)
    ));
    let rig_aff = affordances_vec(rig_reply.get("result"));
    assert!(
        !rig_aff.iter().any(|s| s == "shot --photoreal on"),
        "rig must never suggest photoreal: {rig_aff:?}"
    );
    assert!(
        rig_aff.iter().any(|s| s == "clip-edit:@keyposes_ik"),
        "newly bound rig without animations should suggest clip-edit:@keyposes_ik: {rig_aff:?}"
    );
}

#[test]
fn animated_and_transparent_assets_never_suggest_photoreal() {
    let dir = TempDir::new("p2_aff_no_photoreal");
    let anim_glb = dir.path().join("anim.glb");
    write_static_glb(&anim_glb, "crate", &[], None, false, true);
    let (_, anim_reply) = run_job(&format!(
        r#"{{"op":"inspect","model":"{}","compact":true}}"#,
        esc_path(&anim_glb)
    ));
    let anim_aff = affordances_vec(anim_reply.get("result"));
    assert!(
        !anim_aff.iter().any(|s| s == "shot --photoreal on"),
        "animated GLB must not suggest photoreal: {anim_aff:?}"
    );

    let blend_glb = dir.path().join("blend.glb");
    write_static_glb(
        &blend_glb,
        "pane",
        &[],
        Some(r#"{"name":"tint","alphaMode":"BLEND"}"#),
        false,
        false,
    );
    let (_, blend_reply) = run_job(&format!(
        r#"{{"op":"inspect","model":"{}","compact":true}}"#,
        esc_path(&blend_glb)
    ));
    assert_no_affordances(blend_reply.get("result"), "BLEND unflagged mesh");

    let trans_glb = dir.path().join("trans.glb");
    write_static_glb(
        &trans_glb,
        "prism",
        &[],
        Some(
            r#"{"name":"clear","extensions":{"KHR_materials_transmission":{"transmissionFactor":1.0}}}"#,
        ),
        false,
        false,
    );
    let (_, trans_reply) = run_job(&format!(
        r#"{{"op":"inspect","model":"{}","compact":true}}"#,
        esc_path(&trans_glb)
    ));
    assert_no_affordances(trans_reply.get("result"), "transmissive unflagged mesh");
}

#[test]
fn weapon_cloth_shell_signals_and_elbow_no_false_positive() {
    let dir = TempDir::new("p2_aff_keywords");

    // Combined weapon + cloth
    let combo = dir.path().join("hero.glb");
    write_skinned_glb(
        &combo,
        &["hips", "sword_bone", "cape_bone"],
        "hero_skirt",
        Some(r#"{"name":"silk_trim","alphaMode":"OPAQUE"}"#),
        false,
        false,
        false,
    );
    let (_, combo_reply) = run_job(&format!(
        r#"{{"op":"inspect","model":"{}","compact":true}}"#,
        esc_path(&combo)
    ));
    let combo_aff = affordances_vec(combo_reply.get("result"));
    for expected in [
        "shot.vfx_trails",
        "trigger:on_hitstop",
        "shot.cloth_sway",
        "clip-edit.bake_physics",
    ] {
        assert!(
            combo_aff.iter().any(|s| s == expected),
            "expected '{expected}' in {combo_aff:?}"
        );
    }

    // "elbow" and "axis" must NOT false-positive as "bow" or "axe"
    let elbow = dir.path().join("elbow.glb");
    write_static_glb(&elbow, "LeftElbow", &["axis_helper"], None, false, false);
    let (_, elbow_reply) = run_job(&format!(
        r#"{{"op":"inspect","model":"{}","compact":true}}"#,
        esc_path(&elbow)
    ));
    let elbow_aff = affordances_vec(elbow_reply.get("result"));
    assert_eq!(
        elbow_aff,
        photoreal(),
        "elbow/axis falsely matched weapon keyword: {elbow_aff:?}"
    );

    // _SHELL_MASK vertex attribute -> shot.shell_dynamics
    let shell = dir.path().join("fur.glb");
    write_static_glb(&shell, "pelt", &[], None, true, false);
    let (_, shell_reply) = run_job(&format!(
        r#"{{"op":"inspect","model":"{}","compact":true}}"#,
        esc_path(&shell)
    ));
    let shell_aff = affordances_vec(shell_reply.get("result"));
    assert!(
        shell_aff.iter().any(|s| s == "shot.shell_dynamics"),
        "expected shot.shell_dynamics for _SHELL_MASK: {shell_aff:?}"
    );
}

#[test]
fn make_model_static_weapon_cloth_and_alert_affordances() {
    let dir = TempDir::new("p2_aff_modeler");

    // 1. Opaque static prop (JSON parts)
    let box_out = dir.path().join("box.glb");
    let (_, box_reply) = run_job(&format!(
        r#"{{"op":"make-model","output":"{}","materials":{{"oak":{{"look":"wood"}}}},"parts":{{"crate":{{"box":{{"size":[0.5,0.5,0.5]}},"mat":"oak"}}}}}}"#,
        esc_path(&box_out)
    ));
    assert_eq!(affordances_vec(box_reply.get("result")), photoreal());

    // 2. Weapon + cloth prop (JSON parts)
    let wc_out = dir.path().join("wc.glb");
    let (_, wc_reply) = run_job(&format!(
        r#"{{"op":"make-model","output":"{}","materials":{{"steel":{{"look":"steel"}},"silk":{{"look":"silk"}}}},"parts":{{"sword_blade":{{"box":{{"size":[0.05,0.8,0.02]}},"mat":"steel"}},"cape_panel":{{"box":{{"size":[0.4,0.6,0.02]}},"mat":"silk","deform":"cloth"}}}}}}"#,
        esc_path(&wc_out)
    ));
    let wc_aff = affordances_vec(wc_reply.get("result"));
    for expected in [
        "shot.vfx_trails",
        "trigger:on_hitstop",
        "shot.cloth_sway",
        "clip-edit.bake_physics",
    ] {
        assert!(
            wc_aff.iter().any(|s| s == expected),
            "expected '{expected}' in make-model weapon+cloth aff: {wc_aff:?}"
        );
    }

    // 3. Glass prop omits shot --photoreal on
    let glass_out = dir.path().join("glass.glb");
    let (_, glass_reply) = run_job(&format!(
        r##"{{"op":"make-model","output":"{}","materials":{{"glass":{{"color":"#88ccff"}}}},"parts":{{"pane":{{"box":{{"size":[0.5,0.5,0.05]}},"mat":"glass"}}}}}}"##,
        esc_path(&glass_out)
    ));
    assert_no_affordances(glass_reply.get("result"), "transparent make-model prop");

    // 4. Alert prop (buried part inside larger box via .mm script) -> mesh-qa, mesh-polish
    let alert_out = dir.path().join("alert.glb");
    let (_, alert_reply) = run_job(&format!(
        r#"{{"op":"make-model","output":"{}","script":"outer = box(1,1,1)\ninner = box(0.1,0.1,0.1)"}}"#,
        esc_path(&alert_out)
    ));
    let alert_aff = affordances_vec(alert_reply.get("result"));
    assert!(
        alert_aff.iter().any(|s| s == "mesh-qa") && alert_aff.iter().any(|s| s == "mesh-polish"),
        "expected mesh-qa and mesh-polish for buried alert prop: {alert_aff:?}"
    );
}

#[test]
fn framing_qa_clean_omits_and_violations_attach_affordances() {
    let dir = TempDir::new("p2_aff_framing");
    let glb = dir.path().join("actor.glb");
    write_skinned_glb(
        &glb,
        &["hips", "spine", "head"],
        "actor",
        None,
        true,
        false,
        false,
    );

    // Clean framing
    let (_, clean_reply) = run_job(&format!(
        r#"{{"op":"framing-qa","model":"{}","start_frame":0,"end_frame":4,"camera":{{"shot_size":"full","target":[0,0.85,0],"pos":[0,0.85,4.0]}}}}"#,
        esc_path(&glb)
    ));
    assert_eq!(clean_reply.get("result").get("status").as_str(), "ok");
    assert_no_affordances(clean_reply.get("result"), "clean framing-qa");

    // Out-of-frame + camera penetration (eye right inside actor box)
    let (_, pen_reply) = run_job(&format!(
        r#"{{"op":"framing-qa","model":"{}","start_frame":0,"end_frame":4,"camera":{{"pos":[0,0.5,0.0],"target":[0,0.5,-1.0]}}}}"#,
        esc_path(&glb)
    ));
    let pen_aff = affordances_vec(pen_reply.get("result"));
    assert!(
        pen_aff.iter().any(|s| s == "shot.near_clearance")
            && pen_aff.iter().any(|s| s == "camera.orbit_arc"),
        "expected near_clearance/orbit_arc for framing penetration: {pen_aff:?}"
    );

    // Out-of-frame (camera looking away)
    let (_, oob_reply) = run_job(&format!(
        r#"{{"op":"framing-qa","model":"{}","start_frame":0,"end_frame":4,"camera":{{"pos":[0,0.85,3.0],"target":[5.0,0.85,3.0]}}}}"#,
        esc_path(&glb)
    ));
    let oob_aff = affordances_vec(oob_reply.get("result"));
    assert!(
        oob_aff.iter().any(|s| s == "shot:@camera_rig")
            && oob_aff.iter().any(|s| s == "camera.shot_size"),
        "expected camera_rig/shot_size for out-of-frame: {oob_aff:?}"
    );

    // 180-degree line-of-action violation across cut
    let (_, loa_reply) = run_job(&format!(
        r#"{{"op":"framing-qa","model":"{}","line_of_action":[[0,0],[0,1]],"line_of_action_rule":true,"cuts":[{{"frame":0,"camera":{{"pos":[3,0.85,0.5],"target":[0,0.85,0.5]}}}},{{"frame":1,"camera":{{"pos":[-3,0.85,0.5],"target":[0,0.85,0.5]}}}}]}}"#,
        esc_path(&glb)
    ));
    let loa_aff = affordances_vec(loa_reply.get("result"));
    assert!(
        loa_aff.iter().any(|s| s == "shot.line_of_action_rule")
            && loa_aff.iter().any(|s| s == "camera_keys"),
        "expected LoA affordances: {loa_aff:?}"
    );
}

#[test]
fn score_advisory_emits_affordances_and_gate_stays_within_1800_bytes() {
    let dir = TempDir::new("p2_aff_score");
    let bad_glb = dir.path().join("bad_motion.glb");
    write_skinned_glb(
        &bad_glb,
        &["hips", "spine", "head"],
        "actor",
        None,
        true,
        true,
        true,
    );

    // Advisory mode
    let (_, adv_reply) = run_job(&format!(
        r##"{{"op":"score","model":"{}","clip":"#0","fps":30,"config":{{"feet":[{{"bone":"hips"}}]}},"thresholds":{{"popping":{{"warn":5.0,"fail":15.0}},"foot_slide_cm":{{"warn":1.0,"fail":3.0}}}}}}"##,
        esc_path(&bad_glb)
    ));
    let adv_aff = affordances_vec(adv_reply.get("result"));
    assert!(
        adv_aff
            .iter()
            .any(|s| s == "clip-edit.smooth_spans" || s == "contact-detect"),
        "expected motion/contact affordances in score advisory: {adv_aff:?}"
    );

    // Gate mode with multiple failures + framing_qa must stay strictly <= 1800 bytes total CLI stdout!
    let (gate_stdout, gate_reply) = run_job(&format!(
        r##"{{"op":"score","model":"{}","clip":"#0","fps":30,"output_mode":"gate","config":{{"feet":[{{"bone":"hips"}}]}},"framing_qa":true,"camera":{{"pos":[0,0.5,0.0],"target":[5,0.5,-1]}},"thresholds":{{"popping":{{"warn":1.0,"fail":5.0}},"jitter_m_s2":{{"warn":0.1,"fail":0.5}},"foot_slide_cm":{{"warn":0.1,"fail":0.5}},"floor_penetration_cm":{{"warn":0.1,"fail":0.5}}}}}}"##,
        esc_path(&bad_glb)
    ));
    eprintln!("score gate stdout bytes = {}", gate_stdout.len());
    assert!(
        gate_stdout.len() <= 1_800,
        "score gate CLI stdout exceeded 1800 B ({} B):\n{gate_stdout}",
        gate_stdout.len()
    );
    let gate_res = gate_reply.get("result");
    assert_eq!(gate_res.get("status").as_str(), "FAIL");
    if gate_res.as_obj().contains_key("affordances") {
        let _ = affordances_vec(gate_res);
    }
}
