mod common;
use common::{
    TempDir, esc_path,
    glb::{build_glb, push_f32, push_u16},
    png::decode_png_rgb24,
    run_json,
};
use std::{fs, io::Write, path::Path};

fn write_pcm16_wav(path: &Path, sample_rate: u32, samples: &[f32]) {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        let q = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }
    fs::write(path, out).unwrap();
}

fn tone_wav(path: &Path, dur_s: f64, active_start: f64, active_end: f64) {
    let sr = 24_000usize;
    let n = (dur_s * sr as f64).round() as usize;
    let mut samples = vec![0.0f32; n];
    for (i, s) in samples.iter_mut().enumerate() {
        let t = i as f64 / sr as f64;
        if t >= active_start && t <= active_end {
            *s = (t * 220.0 * std::f64::consts::TAU).sin() as f32 * 0.9;
        }
    }
    write_pcm16_wav(path, sr as u32, &samples);
}

/// Quad labeled "Mouth" with 2 morph targets: target 0 = subtle smile, target 1 = tall jaw open.
fn build_morphed_mouth_glb(path: &Path) {
    let base_pos: [f32; 12] = [
        -0.30, -0.08, 0.0, // BL
        0.30, -0.08, 0.0, // BR
        0.30, 0.08, 0.0, // TR
        -0.30, 0.08, 0.0, // TL
    ];
    let norms: [f32; 12] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let smile_delta: [f32; 12] = [0.0; 12];
    let open_delta: [f32; 12] = [
        0.0, -0.45, 0.0, // BL drops strongly
        0.0, -0.45, 0.0, // BR drops strongly
        0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
    ];
    let indices: [u16; 6] = [0, 1, 2, 0, 2, 3];

    let mut bin = Vec::new();
    let p_bv = push_f32(&mut bin, &base_pos);
    let n_bv = push_f32(&mut bin, &norms);
    let d0_bv = push_f32(&mut bin, &smile_delta);
    let d1_bv = push_f32(&mut bin, &open_delta);
    let i_bv = push_u16(&mut bin, &indices);

    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0]}}],
  "nodes":[{{"name":"Mouth","mesh":0}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[
    {{"buffer":0,"byteOffset":{},"byteLength":{}}},
    {{"buffer":0,"byteOffset":{},"byteLength":{}}},
    {{"buffer":0,"byteOffset":{},"byteLength":{}}},
    {{"buffer":0,"byteOffset":{},"byteLength":{}}},
    {{"buffer":0,"byteOffset":{},"byteLength":{}}}
  ],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[-0.3,-0.08,0],"max":[0.3,0.08,0]}},
    {{"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5126,"count":4,"type":"VEC3","min":[0,0,0],"max":[0,0,0]}},
    {{"bufferView":3,"componentType":5126,"count":4,"type":"VEC3","min":[0,-0.45,0],"max":[0,0,0]}},
    {{"bufferView":4,"componentType":5123,"count":6,"type":"SCALAR"}}
  ],
  "materials":[{{"name":"MouthMat","pbrMetallicRoughness":{{"baseColorFactor":[0.95,0.2,0.2,1],"roughnessFactor":0.6}},"doubleSided":true}}],
  "meshes":[{{
    "weights":[0.0,0.0],
    "primitives":[{{
      "attributes":{{"POSITION":0,"NORMAL":1}},
      "indices":4,
      "material":0,
      "targets":[{{"POSITION":2}},{{"POSITION":3}}]
    }}]
  }}]
}}"#,
        bin.len(),
        p_bv.0,
        p_bv.1,
        n_bv.0,
        n_bv.1,
        d0_bv.0,
        d0_bv.1,
        d1_bv.0,
        d1_bv.1,
        i_bv.0,
        i_bv.1
    );
    fs::write(path, build_glb(&doc, &bin)).unwrap();
}

#[test]
fn direct_lips_supports_single_object_and_multi_actor_overlapping_wavs() {
    let tmp = TempDir::new("direct_lips_multi");
    let head = tmp.path().join("mouth.glb");
    build_morphed_mouth_glb(&head);

    let wav_a = tmp.path().join("a.wav");
    let wav_b = tmp.path().join("b.wav");
    // A speaks cleanly at t=0.04..0.35s, silent afterward; B starts at t=0.25s..0.70s.
    tone_wav(&wav_a, 0.40, 0.02, 0.35);
    tone_wav(&wav_b, 0.45, 0.02, 0.40);

    // 1. Backward compatibility: single-object direct.lips still works.
    let single_png = tmp.path().join("single.png");
    let single_job = format!(
        r#"{{"op":"shot","model":"{}","frame":2,"fps":24,"width":128,"height":96,"renderer":"cpu",
        "floor":false,"background":[0,0,0],"camera":{{"pos":[0,0,1.8],"target":[0,0,0],"fov_deg":45}},
        "direct":{{"lips":{{"actor":0,"node":"Mouth","open":1,"audio":"{}","t0":0.0,"gain":1.0}}}},
        "output":"{}"}}"#,
        esc_path(&head),
        esc_path(&wav_a),
        esc_path(&single_png)
    );
    run_json(&single_job);
    assert!(single_png.exists());

    // 2. Multi-actor overlapping WAVs (A: t0=0.0 -> active f2, f5, silent f11; B: t0=0.20 -> silent f2, active f5, f11).
    let render_multi = |tag: &str, gain: f64, frame: usize| -> Vec<u8> {
        let out = tmp.path().join(format!("{tag}_f{frame}.png"));
        let job = format!(
            r#"{{"op":"shot","renderer":"cpu","fps":24,"frame":{frame},"width":160,"height":96,
            "floor":false,"background":[0,0,0],"camera":{{"pos":[0,0,2.5],"target":[0,0,0],"fov_deg":45}},
            "actors":[
              {{"label":"A","model":"{}","offset":[-0.55,0.25,0]}},
              {{"label":"B","model":"{}","offset":[0.55,0.25,0]}}
            ],
            "direct":{{"lips":[
              {{"actor":0,"node":"Mouth","open":1,"audio":"{}","t0":0.0,"gain":{gain}}},
              {{"actor":1,"node":"Mouth","open":1,"audio":"{}","t0":0.20,"gain":{gain},"visemes":[{{"target":0,"t0":0.0,"t1":0.2,"weight":0.5}}]}}
            ]}},
            "output":"{}"}}"#,
            esc_path(&head),
            esc_path(&head),
            esc_path(&wav_a),
            esc_path(&wav_b),
            esc_path(&out)
        );
        run_json(&job);
        decode_png_rgb24(&out)
    };

    let side_diff = |rgb: &[u8], base: &[u8], x0: usize, x1: usize| -> u64 {
        let mut diff = 0u64;
        for y in 40..88usize {
            for x in x0..x1 {
                let p = (y * 160 + x) * 3;
                diff += (0..3)
                    .map(|c| u64::from(rgb[p + c].abs_diff(base[p + c])))
                    .sum::<u64>();
            }
        }
        diff
    };

    let base2 = render_multi("base", 0.0, 2);
    let act2 = render_multi("act", 1.0, 2);
    // f2 (~0.083s): only A speaks -> left half lower jaw moves, right half matches base!
    assert!(
        side_diff(&act2, &base2, 10, 75) > 2000 && side_diff(&act2, &base2, 85, 150) == 0,
        "at f2 only actor 0 should move (L={}, R={})",
        side_diff(&act2, &base2, 10, 75),
        side_diff(&act2, &base2, 85, 150)
    );

    let base6 = render_multi("base", 0.0, 6);
    let act6 = render_multi("act", 1.0, 6);
    // f6 (~0.25s): both A and B speak simultaneously -> both halves move independently!
    assert!(
        side_diff(&act6, &base6, 10, 75) > 2000 && side_diff(&act6, &base6, 85, 150) > 2000,
        "at f6 both actors should speak simultaneously (L={}, R={})",
        side_diff(&act6, &base6, 10, 75),
        side_diff(&act6, &base6, 85, 150)
    );

    let base11 = render_multi("base", 0.0, 11);
    let act11 = render_multi("act", 1.0, 11);
    // f11 (~0.458s): A's WAV ended cleanly while B keeps speaking -> only right half moves!
    assert!(
        side_diff(&act11, &base11, 10, 75) == 0 && side_diff(&act11, &base11, 85, 150) > 2000,
        "at f11 only actor 1 should keep speaking (L={}, R={})",
        side_diff(&act11, &base11, 10, 75),
        side_diff(&act11, &base11, 85, 150)
    );

    // 3. Missing audio in array entry and duplicate actor must error cleanly.
    let run_err = |job: &str| -> String {
        let mut child = std::process::Command::new(common::bin())
            .args(["submit", "--standalone", "--json", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(job.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(!out.status.success(), "expected failure for {job}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };

    let missing = run_err(&format!(
        r#"{{"op":"shot","renderer":"cpu","frame":0,"width":64,"height":64,
        "actors":[{{"model":"{}"}},{{"model":"{}"}}],
        "direct":{{"lips":[
          {{"actor":0,"node":"Mouth","open":1,"audio":"{}"}},
          {{"actor":1,"node":"Mouth","open":1,"audio":"missing_b.wav"}}
        ]}},"output":"{}"}}"#,
        esc_path(&head),
        esc_path(&head),
        esc_path(&wav_a),
        esc_path(&tmp.path().join("err1.png"))
    ));
    assert!(
        missing.contains("direct.lips.1.audio") && missing.contains("missing_b.wav"),
        "expected missing array audio path in error: {missing}"
    );

    let dup = run_err(&format!(
        r#"{{"op":"shot","renderer":"cpu","frame":0,"width":64,"height":64,
        "actors":[{{"model":"{}"}},{{"model":"{}"}}],
        "direct":{{"lips":[
          {{"actor":0,"node":"Mouth","open":1,"audio":"{}"}},
          {{"actor":0,"node":"Mouth","open":1,"audio":"{}"}}
        ]}},"output":"{}"}}"#,
        esc_path(&head),
        esc_path(&head),
        esc_path(&wav_a),
        esc_path(&wav_b),
        esc_path(&tmp.path().join("err2.png"))
    ));
    assert!(
        dup.contains("duplicate actor"),
        "expected duplicate actor rejection: {dup}"
    );
}
