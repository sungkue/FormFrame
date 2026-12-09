use super::{glb::append_box_bone, json::Val};
use std::{fs, path::Path};

pub fn build_action_gltf(dir: &Path, name: &str, base_color: [f32; 4], time_scale: f32) {
    let mut verts = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    let mut tris = Vec::new();

    // Joint 0 = hips (node 1 at [0, 0.9, 0]): torso box
    append_box_bone(
        &mut verts,
        &mut joints,
        &mut weights,
        &mut tris,
        [-0.22, 0.70, -0.14],
        [0.22, 1.55, 0.14],
        0,
    );
    // Joint 1 = ankle.L (node 2, child of hips, rest local [0, -0.55, 0] -> world y=0.35): foot box
    append_box_bone(
        &mut verts,
        &mut joints,
        &mut weights,
        &mut tris,
        [-0.18, 0.27, -0.12],
        [-0.02, 0.43, 0.16],
        1,
    );
    // Joint 2 = hand.R (node 3, child of hips, rest local [0.35, 0.15, 0] -> world [0.35, 1.05, 0]): blade/hand
    append_box_bone(
        &mut verts,
        &mut joints,
        &mut weights,
        &mut tris,
        [0.25, 0.97, -0.08],
        [0.45, 1.15, 0.55],
        2,
    );

    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let mut bin = Vec::new();
    for p in &verts {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
            bin.extend(p[k].to_le_bytes());
        }
    }
    let pos_len = bin.len();
    for j in &joints {
        bin.extend(j);
    }
    let jnt_len = bin.len() - pos_len;
    for w in &weights {
        for &val in w {
            bin.extend(val.to_le_bytes());
        }
    }
    let wgt_len = bin.len() - pos_len - jnt_len;
    for t in &tris {
        for &idx in t {
            bin.extend(idx.to_le_bytes());
        }
    }
    let idx_len = bin.len() - pos_len - jnt_len - wgt_len;
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let ibm_off = bin.len();
    // Rest world positions: hips=[0,0.9,0], ankle.L=[0,0.35,0], hand.R=[0.35,1.05,0]
    for inv in [[0.0f32, -0.9, 0.0], [0.0, -0.35, 0.0], [-0.35, -1.05, 0.0]] {
        let mat = [
            1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, inv[0], inv[1], inv[2],
            1.0,
        ];
        for v in mat {
            bin.extend(v.to_le_bytes());
        }
    }
    let ibm_len = 64 * 3;

    // Animation Track 0: hips translation
    let hips_times = [
        0.0f32,
        0.40 * time_scale,
        0.80 * time_scale,
        1.00 * time_scale,
    ];
    let hips_vals = [
        [-0.80f32, 0.90, 0.0],
        [-0.80, 0.90, 0.0],
        [0.90, 0.90, 0.0],
        [0.90, 0.90, 0.0],
    ];
    // Animation Track 1: ankle.L local translation (world y = 0.90 + local.y)
    // Stomps down to local y=-0.88 (world y=0.02) and holds 0.20..0.34, then lifts back up
    let ankle_times = [
        0.0f32,
        0.14 * time_scale,
        0.20 * time_scale,
        0.34 * time_scale,
        0.45 * time_scale,
        1.00 * time_scale,
    ];
    let ankle_vals = [
        [0.0f32, -0.55, 0.0],
        [0.0, -0.55, 0.0],
        [0.0, -0.88, 0.0],
        [0.0, -0.88, 0.0],
        [0.0, -0.50, 0.0],
        [0.0, -0.50, 0.0],
    ];
    // Animation Track 2: hand.R local translation (whips fast 0.42..0.65)
    let hand_times = [
        0.0f32,
        0.42 * time_scale,
        0.65 * time_scale,
        1.00 * time_scale,
    ];
    let hand_vals = [
        [0.35f32, 0.15, 0.0],
        [0.35, 0.15, 0.0],
        [-0.65, 0.35, 1.25],
        [-0.65, 0.35, 1.25],
    ];

    let push_f32s = |bin: &mut Vec<u8>, s: &[f32]| -> (usize, usize) {
        let off = bin.len();
        for &v in s {
            bin.extend(v.to_le_bytes());
        }
        (off, bin.len() - off)
    };
    let push_v3s = |bin: &mut Vec<u8>, s: &[[f32; 3]]| -> (usize, usize) {
        let off = bin.len();
        for v in s {
            for &c in v {
                bin.extend(c.to_le_bytes());
            }
        }
        (off, bin.len() - off)
    };

    let (ht_off, ht_len) = push_f32s(&mut bin, &hips_times);
    let (hv_off, hv_len) = push_v3s(&mut bin, &hips_vals);
    let (at_off, at_len) = push_f32s(&mut bin, &ankle_times);
    let (av_off, av_len) = push_v3s(&mut bin, &ankle_vals);
    let (rt_off, rt_len) = push_f32s(&mut bin, &hand_times);
    let (rv_off, rv_len) = push_v3s(&mut bin, &hand_vals);

    let bin_name = format!("{name}.bin");
    fs::write(dir.join(&bin_name), &bin).unwrap();
    let gltf = format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "scene": 0,
  "scenes": [{{"nodes": [0, 1]}}],
  "nodes": [
    {{"name": "Body", "mesh": 0, "skin": 0}},
    {{"name": "hips", "translation": [-0.8, 0.9, 0.0], "children": [2, 3]}},
    {{"name": "ankle.L", "translation": [0.0, -0.55, 0.0]}},
    {{"name": "hand.R", "translation": [0.35, 0.15, 0.0]}}
  ],
  "skins": [{{"joints": [1, 2, 3], "inverseBindMatrices": 4}}],
  "materials": [{{
    "name": "HeroMat",
    "pbrMetallicRoughness": {{
      "baseColorFactor": [{}, {}, {}, {}],
      "metallicFactor": 0.0,
      "roughnessFactor": 0.85
    }}
  }}],
  "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2}}, "indices": 3, "material": 0}}]}}],
  "animations": [{{
    "name": "Action",
    "samplers": [
      {{"input": 5, "interpolation": "LINEAR", "output": 6}},
      {{"input": 7, "interpolation": "LINEAR", "output": 8}},
      {{"input": 9, "interpolation": "LINEAR", "output": 10}}
    ],
    "channels": [
      {{"sampler": 0, "target": {{"node": 1, "path": "translation"}}}},
      {{"sampler": 1, "target": {{"node": 2, "path": "translation"}}}},
      {{"sampler": 2, "target": {{"node": 3, "path": "translation"}}}}
    ]
  }}],
  "buffers": [{{"byteLength": {total}, "uri": "{bin_name}"}}],
  "bufferViews": [
    {{"buffer": 0, "byteOffset": 0, "byteLength": {pos_len}}},
    {{"buffer": 0, "byteOffset": {pos_len}, "byteLength": {jnt_len}}},
    {{"buffer": 0, "byteOffset": {wgt_off}, "byteLength": {wgt_len}}},
    {{"buffer": 0, "byteOffset": {idx_off}, "byteLength": {idx_len}}},
    {{"buffer": 0, "byteOffset": {ibm_off}, "byteLength": {ibm_len}}},
    {{"buffer": 0, "byteOffset": {ht_off}, "byteLength": {ht_len}}},
    {{"buffer": 0, "byteOffset": {hv_off}, "byteLength": {hv_len}}},
    {{"buffer": 0, "byteOffset": {at_off}, "byteLength": {at_len}}},
    {{"buffer": 0, "byteOffset": {av_off}, "byteLength": {av_len}}},
    {{"buffer": 0, "byteOffset": {rt_off}, "byteLength": {rt_len}}},
    {{"buffer": 0, "byteOffset": {rv_off}, "byteLength": {rv_len}}}
  ],
  "accessors": [
    {{"bufferView": 0, "componentType": 5126, "count": {vc}, "type": "VEC3", "min": [{}, {}, {}], "max": [{}, {}, {}]}},
    {{"bufferView": 1, "componentType": 5121, "count": {vc}, "type": "VEC4"}},
    {{"bufferView": 2, "componentType": 5126, "count": {vc}, "type": "VEC4"}},
    {{"bufferView": 3, "componentType": 5123, "count": {ic}, "type": "SCALAR"}},
    {{"bufferView": 4, "componentType": 5126, "count": 3, "type": "MAT4"}},
    {{"bufferView": 5, "componentType": 5126, "count": 4, "type": "SCALAR", "min": [0.0], "max": [{time_scale}]}},
    {{"bufferView": 6, "componentType": 5126, "count": 4, "type": "VEC3"}},
    {{"bufferView": 7, "componentType": 5126, "count": 6, "type": "SCALAR", "min": [0.0], "max": [{time_scale}]}},
    {{"bufferView": 8, "componentType": 5126, "count": 6, "type": "VEC3"}},
    {{"bufferView": 9, "componentType": 5126, "count": 4, "type": "SCALAR", "min": [0.0], "max": [{time_scale}]}},
    {{"bufferView": 10, "componentType": 5126, "count": 4, "type": "VEC3"}}
  ]
}}"#,
        base_color[0],
        base_color[1],
        base_color[2],
        base_color[3],
        lo[0],
        lo[1],
        lo[2],
        hi[0],
        hi[1],
        hi[2],
        total = bin.len(),
        wgt_off = pos_len + jnt_len,
        idx_off = pos_len + jnt_len + wgt_len,
        vc = verts.len(),
        ic = tris.len() * 3,
    );
    fs::write(dir.join(format!("{name}.gltf")), gltf).unwrap();
}

pub struct PropDef {
    pub name: &'static str,
    pub pos: [f32; 3],
    pub lo: [f32; 3],
    pub hi: [f32; 3],
    pub children: Vec<(&'static str, [f32; 3])>,
}

pub struct Fx {
    /// Z of the Hips (the whole character is moved so goals sit at a comfortable reach).
    pub hips_z: f32,
    pub props: Vec<PropDef>,
    /// Non-skinned helper nodes parented under RightHand.
    pub hand_children: Vec<(&'static str, [f32; 3])>,
}

const CUP_GOAL: [f32; 3] = [0.35, 1.05, 0.40];
const ROT_PALM_FWD: &str = "[0,0,0,1]";

pub fn fx_cup_at(pos: [f32; 3]) -> Fx {
    Fx {
        hips_z: 0.20,
        props: vec![PropDef {
            name: "Cup",
            pos,
            lo: [0.0, -0.05, -0.04],
            hi: [0.08, 0.05, 0.04],
            children: vec![],
        }],
        hand_children: vec![],
    }
}

pub fn fx_cup() -> Fx {
    fx_cup_at(CUP_GOAL)
}

pub fn cup_reach(reach_start: u32, contact_start: u32) -> String {
    format!(
        r#"{{"id":"cup","arm":"right_arm","prop":"Cup","prop_anchor":[0,0,0],"hand_offset":[0.02,-0.05,0],"target_rotation":{ROT_PALM_FWD},"reach_start":{reach_start},"contact_start":{contact_start},"contact_end":40,"release_end":48}}"#
    )
}

pub fn v3(v: &Val) -> [f64; 3] {
    let a = v.as_arr();
    [a[0].as_f64(), a[1].as_f64(), a[2].as_f64()]
}

pub fn grip_status(res: &Val, i: usize) -> String {
    res.get("grip_checks").as_arr()[i]
        .get("status")
        .as_str()
        .to_string()
}
