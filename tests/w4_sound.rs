//! Wave 4, sound / edit / beat-detect: a requested value is either used, refused at parse naming
//! the field and its range, or reported in `adjusted`; silence reads null, never a sentinel.
mod common;
use common::{
    TempDir, esc_path,
    json::{Val, parse_json},
    run_cli, run_cli_checked,
};
use std::{fs, path::Path};

fn refused(job: &str) -> String {
    let out = run_cli(&["submit", "--standalone", "--json", "-"], Some(job), None);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(!out.status.success(), "{text}");
    parse_json(&text).get("error").as_str().to_owned()
}

/// Runs a sound request writing `name` in `dir`: the whole reply.
fn sound(dir: &Path, name: &str, job: &str) -> Val {
    let path = dir.join(name);
    let job = job.replacen('{', &format!(r#"{{"output":"{}","#, esc_path(&path)), 1);
    run_cli_checked(dir, None, &job)
}

fn rows<'a>(reply: &'a Val, field: &str) -> Vec<&'a Val> {
    reply
        .get("adjusted")
        .as_arr_or_empty()
        .iter()
        .filter(|r| r.get("field").as_str() == field)
        .collect()
}

/// 16-bit mono PCM WAV of `samples` at `sr`.
fn wav(path: &Path, sr: u32, samples: &[f64]) {
    let data = (samples.len() * 2) as u32;
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&sr.to_le_bytes());
    b.extend_from_slice(&(sr * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&((s * 32767.).round() as i16).to_le_bytes());
    }
    fs::write(path, b).unwrap();
}

#[test]
fn constants_outside_the_synthesis_range_are_refused_with_field_and_range() {
    for (src, field, range) in [
        (r#"{"osc":"pulse","hz":220,"duty":1.7}"#, "duty", "[0, 1]"),
        (
            r#"{"osc":"sine","hz":220,"am":{"hz":5,"depth":3}}"#,
            "am.depth",
            "[0, 1]",
        ),
        (r#"{"glottal":{"f0":120,"oq":30}}"#, "glottal.oq", "[0, 1]"),
        (
            r#"{"glottal":{"f0":120,"sub":-0.5}}"#,
            "glottal.sub",
            "[0, 1]",
        ),
        (r#"{"osc":"sine","hz":-50}"#, "hz", ">= 0"),
    ] {
        let e = refused(&format!(
            r#"{{"op":"sound","dry_run":true,"duration_s":0.5,"layers":[{{"id":"p","source":{src}}}]}}"#
        ));
        assert!(
            e.contains(&format!("layers[0].{field}")) || e.contains(field),
            "{e}"
        );
        assert!(e.contains(range), "{field}: {e}");
    }
    let e = refused(
        r#"{"op":"sound","dry_run":true,"duration_s":0.5,"layers":[{"id":"p","source":{"osc":"sine","hz":220},"pan":1.8}]}"#,
    );
    assert!(e.contains("layers[0].pan") && e.contains("[-1, 1]"), "{e}");
}

#[test]
fn keyed_values_leaving_the_range_give_one_row_with_the_extreme_and_the_limit() {
    let t = TempDir::new("w4_sound_keys");
    let r = sound(
        t.path(),
        "k.wav",
        r#"{"op":"sound","duration_s":0.5,"layers":[{"id":"v","source":{"glottal":{"f0":120,"oq":[[0,0.5],[0.2,3],[0.4,0.6]]}}}]}"#,
    );
    let oq = rows(&r, "layers.0.source.glottal.oq");
    assert_eq!(oq.len(), 1, "{:?}", r.get("adjusted"));
    assert_eq!(oq[0].get("got").as_f64(), 3.);
    assert_eq!(oq[0].get("used").as_f64(), 1.);
    assert_eq!(oq[0].get("why").as_str(), "above_max");
}

#[test]
fn a_silent_layer_reads_null_not_a_sentinel() {
    let t = TempDir::new("w4_sound_silent");
    // a pulse high for the whole period is a constant, and the oscillator removes its mean: 0
    let r = sound(
        t.path(),
        "s.wav",
        r#"{"op":"sound","duration_s":0.5,"layers":[{"id":"p","source":{"osc":"pulse","hz":220,"duty":1}}]}"#,
    );
    let res = r.get("result");
    let cols: Vec<&str> = res
        .get("layer_cols")
        .as_arr()
        .iter()
        .map(Val::as_str)
        .collect();
    let row = res.get("layers").as_arr()[0].as_arr();
    for c in ["peak_db", "lufs_i", "lufs_max_m", "centroid_hz"] {
        let i = cols.iter().position(|x| *x == c).unwrap();
        assert_eq!(row[i], Val::Null, "{c}: {:?}", row[i]);
    }
    for c in ["peak_db", "lufs_i", "centroid_hz", "rms_db"] {
        assert_eq!(*res.get("total").get(c), Val::Null, "total.{c}");
    }
    // and a sounding layer keeps its numbers
    let r = sound(
        t.path(),
        "a.wav",
        r#"{"op":"sound","duration_s":0.5,"layers":[{"id":"a","source":{"osc":"sine","hz":1000},"env":{"a":0}}]}"#,
    );
    let res = r.get("result");
    let cols: Vec<&str> = res
        .get("layer_cols")
        .as_arr()
        .iter()
        .map(Val::as_str)
        .collect();
    let row = res.get("layers").as_arr()[0].as_arr();
    let c = row[cols.iter().position(|x| *x == "centroid_hz").unwrap()].as_f64();
    assert!((c - 1000.).abs() < 50., "{c}");
}

#[test]
fn an_on_match_that_matches_no_event_is_refused_with_the_event_names() {
    let e = refused(
        r#"{"op":"sound","dry_run":true,"duration_s":1,"shots":[{"events":[{"name":"hit","t_s":0.2},{"name":"step","t_s":0.5}]}],"layers":[{"id":"w","preset":"impact","on":{"match":"hti"}}]}"#,
    );
    assert!(
        e.contains("layers[0].on.match") && e.contains("matches no event"),
        "{e}"
    );
    assert!(e.contains("hit") && e.contains("step"), "{e}");
}

#[test]
fn an_audio_trim_past_the_timeline_end_is_reported() {
    let t = TempDir::new("w4_edit_trim");
    let a = t.path().join("tone.wav");
    let sr = 48000;
    wav(
        &a,
        sr,
        &(0..2 * sr)
            .map(|i| 0.3 * (i as f64 * 0.05).sin())
            .collect::<Vec<_>>(),
    );
    let out = t.path().join("e.mp4");
    let r = run_cli_checked(
        t.path(),
        None,
        &format!(
            r#"{{"op":"edit","output":"{}","width":64,"height":64,"fps":30,"clips":[{{"color":[0,0,0],"duration_s":1}}],"audio_tracks":[{{"audio":"{}","trim":[0,2]}}]}}"#,
            esc_path(&out),
            esc_path(&a)
        ),
    );
    let tr = rows(&r, "audio_tracks.0.trim");
    assert_eq!(tr.len(), 1, "{r:?}");
    let used: Vec<f64> = tr[0].get("used").as_arr().iter().map(Val::as_f64).collect();
    assert_eq!(used, [0., 1.]);
    assert_eq!(tr[0].get("why").as_str(), "after_timeline_end");
}

#[test]
fn beat_detect_without_tempo_reads_null_and_a_cut_file_is_reported() {
    let t = TempDir::new("w4_beat");
    let silent = t.path().join("silent.wav");
    wav(&silent, 44100, &vec![0.; 44100 * 2]);
    let r = run_cli_checked(
        t.path(),
        None,
        &format!(
            r#"{{"op":"beat-detect","audio":"{}","fps":30}}"#,
            esc_path(&silent)
        ),
    );
    let res = r.get("result");
    for k in ["bpm", "beat_period_s", "confidence"] {
        assert_eq!(*res.get(k), Val::Null, "{k}");
    }
    assert_eq!(res.get("sample_rate").as_f64(), 22050.);
    assert_eq!(rows(&r, "audio").len(), 0);

    // clicks every 0.5 s for 3 s, analysed for 1 s
    let clicks = t.path().join("clicks.wav");
    let mut pcm = vec![0.; 44100 * 3];
    for k in 0..6 {
        pcm[k * 22050] = 0.9;
    }
    wav(&clicks, 44100, &pcm);
    let r = run_cli_checked(
        t.path(),
        None,
        &format!(
            r#"{{"op":"beat-detect","audio":"{}","fps":30,"max_duration_s":1}}"#,
            esc_path(&clicks)
        ),
    );
    let res = r.get("result");
    assert_eq!(res.get("duration_s").as_f64(), 1.);
    let cut = rows(&r, "audio");
    assert_eq!(cut.len(), 1, "{r:?}");
    assert_eq!(cut[0].get("why").as_str(), "cut_at_max_duration_s");
    for t in res.get("onsets_s").as_arr() {
        let ms = t.as_f64() * 1000.;
        assert!((ms - ms.round()).abs() < 1e-6, "{ms}");
    }
    // the full file is not cut
    let r = run_cli_checked(
        t.path(),
        None,
        &format!(
            r#"{{"op":"beat-detect","audio":"{}","fps":30}}"#,
            esc_path(&clicks)
        ),
    );
    assert_eq!(rows(&r, "audio").len(), 0);
    assert_eq!(r.get("result").get("duration_s").as_f64(), 3.);
}

/// High-frequency energy ratio via RMS of first differences normalized by signal RMS.
fn hf_tilt_ratio(wav_bytes: &[u8]) -> f64 {
    let pcm = &wav_bytes[44..];
    let samples: Vec<f64> = pcm
        .chunks_exact(4)
        .map(|f| i16::from_le_bytes([f[0], f[1]]) as f64 / 32768.0)
        .collect();
    let rms = (samples.iter().map(|s| s * s).sum::<f64>() / samples.len() as f64).sqrt();
    assert!(rms > 1e-4, "dust render is unexpectedly silent: rms={rms}");
    let diff_sq: f64 = samples.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
    (diff_sq / (samples.len() - 1) as f64).sqrt() / rms
}

#[test]
fn dust_color_enum_matches_noise_and_orders_spectral_tilt() {
    let t = TempDir::new("w4_sound_dust_color");
    let job = |color: &str| {
        format!(
            r#"{{"op":"sound","seed":7,"duration_s":1.0,"layers":[{{"id":"d","source":{{"dust":{{"density_hz":200,"decay_ms":1{color}}}}}}}]}}"#
        )
    };
    sound(t.path(), "default.wav", &job(""));
    sound(t.path(), "white.wav", &job(r#","color":"white""#));
    sound(t.path(), "pink.wav", &job(r#","color":"pink""#));
    sound(t.path(), "brown.wav", &job(r#","color":"brown""#));

    let default_bytes = fs::read(t.path().join("default.wav")).unwrap();
    let white_bytes = fs::read(t.path().join("white.wav")).unwrap();
    let pink_bytes = fs::read(t.path().join("pink.wav")).unwrap();
    let brown_bytes = fs::read(t.path().join("brown.wav")).unwrap();
    assert_eq!(
        default_bytes, white_bytes,
        "omitted dust.color must match \"white\""
    );

    let r_white = hf_tilt_ratio(&white_bytes);
    let r_pink = hf_tilt_ratio(&pink_bytes);
    let r_brown = hf_tilt_ratio(&brown_bytes);
    assert!(
        r_brown < r_pink && r_pink < r_white,
        "expected brown < pink < white HF tilt ratio, got brown={r_brown} pink={r_pink} white={r_white}"
    );

    let err_str = refused(&job(r#","color":"purple""#));
    assert!(
        err_str.contains("color") && (err_str.contains("purple") || err_str.contains("white")),
        "{err_str}"
    );
    let err_num = refused(&job(r#","color":1200"#));
    assert!(err_num.contains("color"), "{err_num}");
}
