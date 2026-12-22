//! `sound` op: every expectation comes from a formula or a standard (BS.1770 / EBU Tech 3341,
//! Butterworth under the bilinear transform, Euler-Bernoulli beams, 1/d spreading, Doppler), not
//! from a run. Presets are checked for what can be measured (shape, determinism), never for taste.
mod common;
use common::{
    TempDir, esc_path,
    json::{Val, parse_json},
    run_cli, run_cli_checked,
};
use std::{
    f64::consts::{PI, TAU},
    fs,
    path::Path,
    process::Command,
};

/// Runs `job` (a sound request without `output`) writing `name` in `dir`: (result, frames, sample rate).
fn render(dir: &Path, name: &str, job: &str) -> (Val, Vec<[f64; 2]>, f64) {
    let path = dir.join(name);
    let job = job.replacen('{', &format!(r#"{{"output":"{}","#, esc_path(&path)), 1);
    let result = run_cli_checked(dir, None, &job).get("result").clone();
    let (sr, frames) = read_wav(&fs::read(&path).unwrap());
    (result, frames, sr)
}

/// The measurements of `job` run as a dry run (nothing written).
fn preview(dir: &Path, job: &str) -> Val {
    let job = job.replacen('{', r#"{"dry_run":true,"#, 1);
    run_cli_checked(dir, None, &job)
        .get("result")
        .get("preview")
        .clone()
}

/// The error text of a request that must be refused.
fn refused(job: &str) -> String {
    let out = run_cli(&["submit", "--standalone", "--json", "-"], Some(job), None);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(!out.status.success(), "{text}");
    parse_json(&text).get("error").as_str().to_owned()
}

/// 16-bit PCM WAV -> (sample rate, [left, right] frames in [-1, 1]).
fn read_wav(b: &[u8]) -> (f64, Vec<[f64; 2]>) {
    assert!(&b[..4] == b"RIFF" && &b[8..12] == b"WAVE", "not a WAV");
    let (mut at, mut fmt, mut data) = (12, &b[..0], &b[..0]);
    while at + 8 <= b.len() {
        let len = u32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &b[at + 8..(at + 8 + len).min(b.len())];
        match &b[at..at + 4] {
            b"fmt " => fmt = body,
            b"data" => data = body,
            _ => {}
        }
        at += 8 + len + (len & 1);
    }
    let u16_at = |i: usize| u16::from_le_bytes([fmt[i], fmt[i + 1]]);
    assert_eq!((u16_at(0), u16_at(14)), (1, 16), "16-bit PCM");
    let ch = u16_at(2) as usize;
    let sr = u32::from_le_bytes(fmt[4..8].try_into().unwrap()) as f64;
    let s = |f: &[u8], c: usize| i16::from_le_bytes([f[2 * c], f[2 * c + 1]]) as f64 / 32768.;
    let frames = data
        .chunks_exact(2 * ch)
        .map(|f| [s(f, 0), s(f, ch - 1)])
        .collect();
    (sr, frames)
}

fn mid(x: &[[f64; 2]]) -> Vec<f64> {
    x.iter().map(|f| f[0] + f[1]).collect()
}

fn crossings(x: &[f64]) -> usize {
    x.windows(2).filter(|w| (w[0] < 0.) != (w[1] < 0.)).count()
}

/// Column `col` of layer `id` in `layers` (by `layer_cols`).
fn layer<'a>(r: &'a Val, id: &str, col: &str) -> &'a Val {
    let cols = r.get("layer_cols").as_arr();
    let c = cols
        .iter()
        .position(|c| c.as_str() == col)
        .unwrap_or_else(|| panic!("no layer column {col}: {r:?}"));
    let row = r
        .get("layers")
        .as_arr()
        .iter()
        .find(|row| row.as_arr()[0].as_str() == id)
        .unwrap_or_else(|| panic!("no layer {id}: {r:?}"));
    &row.as_arr()[c]
}

/// A trajectory_out document: one actor `car` at `pos(t)`, the camera at the origin looking down -Z.
fn trajectory(path: &Path, fps: f64, frames: usize, pos: impl Fn(f64) -> [f64; 3]) {
    let rows: Vec<String> = (0..frames)
        .map(|f| {
            let t = f as f64 / fps;
            let [x, y, z] = pos(t);
            format!(
                r#"{{"frame":{f},"time_s":{t},"actors":{{"car":{{"pos":[{x},{y},{z}],"rot_xyzw":[0,0,0,1],"scale":[1,1,1]}}}},"camera":{{"pos":[0,0,0],"target":[0,0,-1],"up":[0,1,0]}}}}"#
            )
        })
        .collect();
    let doc = format!(
        r#"{{"units":{{"pos":"m","rot":"quat_xyzw","up":"+Y","time":"s"}},"space":"gltf","fps":{fps},"frames":[{}]}}"#,
        rows.join(",")
    );
    fs::write(path, doc).unwrap();
}

#[test]
fn sine_crosses_zero_twice_per_period_and_centres_its_spectrum() {
    let dir = TempDir::new("w3i_sine");
    let (r, x, sr) = render(
        dir.path(),
        "sine.wav",
        r#"{"op":"sound","duration_s":2,"layers":[{"id":"tone","source":{"osc":"sine","hz":440},"gain_db":-6}]}"#,
    );
    assert_eq!((sr, x.len()), (48000., 96000), "2 s at 48 kHz");
    let n = crossings(&mid(&x[48000..]));
    assert!(n.abs_diff(880) <= 1, "{n} zero crossings in [1, 2) s");
    let c = layer(&r, "tone", "centroid_hz").as_f64();
    assert!((c - 440.).abs() <= 5., "{r:?}");
}

#[test]
fn low_pass_follows_the_bilinear_butterworth_response() {
    // TPT SVF = analogue Butterworth through the bilinear transform prewarped at fc:
    // attenuation 10 log10(1 + (tan(pi f / sr) / tan(pi fc / sr))^4): 12.37 dB at 2 kHz, 42.74 dB at 10 kHz.
    let dir = TempDir::new("w3i_lpf");
    let tone = |id: &str, hz: f64, chain: &str| {
        format!(
            r#"{{"id":"{id}","source":{{"osc":"sine","hz":{hz}}},"chain":[{chain}],"gain_db":-12}}"#
        )
    };
    let lpf = r#"{"lpf":{"hz":1000,"q":0.70710678}}"#;
    let r = preview(
        dir.path(),
        &format!(
            r#"{{"op":"sound","duration_s":2,"layers":[{},{},{},{}]}}"#,
            tone("d2", 2000., ""),
            tone("w2", 2000., lpf),
            tone("d10", 10000., ""),
            tone("w10", 10000., lpf)
        ),
    );
    for (f, dry, wet) in [(2000., "d2", "w2"), (10000., "d10", "w10")] {
        let ratio = (PI * f / 48000.).tan() / (PI * 1000. / 48000.).tan();
        let want = 10. * (1. + ratio.powi(4)).log10();
        // same frequency, so K-weighting cancels; each lufs_i is rounded to 0.1
        let got = layer(&r, dry, "lufs_i").as_f64() - layer(&r, wet, "lufs_i").as_f64();
        assert!(
            (got - want).abs() <= 0.2,
            "{f} Hz: {got} dB down, want {want}"
        );
    }
}

#[test]
fn ebu_tech_3341_case_1_reads_its_own_level() {
    // stereo 1 kHz sine at L dBFS per channel reads L LUFS; the centre pan's equal-power law puts
    // cos(pi/4) of the source in each channel, so the unit sine needs L + 20 log10(sqrt 2) dB.
    let dir = TempDir::new("w3i_ebu");
    for (sr, level) in [(48000, -23.), (48000, -33.), (44100, -23.)] {
        let gain = level + 20. * 2f64.sqrt().log10();
        let r = preview(
            dir.path(),
            &format!(
                r#"{{"op":"sound","duration_s":20,"sample_rate":{sr},"layers":[{{"id":"tone","source":{{"osc":"sine","hz":1000}},"gain_db":{gain}}}]}}"#
            ),
        );
        let t = r.get("total");
        assert!(
            (t.get("lufs_i").as_f64() - level).abs() <= 0.1,
            "{sr} {level}: {t:?}"
        );
        assert!(
            (t.get("peak_db").as_f64() - level).abs() <= 0.1,
            "{sr} {level}: {t:?}"
        );
        assert_eq!(t.get("clip_n").as_f64(), 0.);
    }
}

#[test]
fn a_mode_rings_for_its_t60_and_a_bar_follows_euler_bernoulli() {
    let dir = TempDir::new("w3i_modal");
    let (_, x, sr) = render(
        dir.path(),
        "ring.wav",
        r#"{"op":"sound","duration_s":1.5,"master":{"limiter_db":null},"layers":[{"id":"ring","source":{"modal":{"modes":[[500,1.0,1]]}},"env":{"a":0.0002},"at_s":0,"gain_db":-6}]}"#,
    );
    let win = (sr * 0.01) as usize;
    let rms: Vec<f64> = mid(&x)
        .chunks_exact(win)
        .map(|c| (c.iter().map(|v| v * v).sum::<f64>() / win as f64).sqrt())
        .collect();
    let (top, peak) = rms
        .iter()
        .enumerate()
        .fold((0, 0.), |m, (i, &v)| if v > m.1 { (i, v) } else { m });
    assert!(peak > 1e-2, "the strike is audible: 10 ms RMS {peak}");
    let fall = rms[top..]
        .iter()
        .position(|&v| v <= peak * 1e-3)
        .expect("falls 60 dB within the sound");
    let t60 = fall as f64 * 0.01;
    assert!((t60 - 1.).abs() <= 0.05, "peak to -60 dB in {t60} s");

    // free-free bar: f1 = 4.730^2 / (2 pi) h / L^2 sqrt(E / (12 rho)) = 207.5 Hz for steel 0.5 x 0.01 m;
    // f2 / f1 = (7.8532 / 4.7300)^2
    let r = preview(
        dir.path(),
        r#"{"op":"sound","duration_s":1,"layers":[{"id":"bar","source":{"modal":{"shape":"bar","material":"steel","size_m":0.5,"thickness_m":0.01}},"at_s":0}]}"#,
    );
    let f1 =
        4.730_040_745f64.powi(2) / TAU * 0.01 / 0.5f64.powi(2) * (200e9f64 / (12. * 7850.)).sqrt();
    let f2 = f1 * (7.853_204_624f64 / 4.730_040_745).powi(2);
    let row = r
        .get("modal")
        .as_arr()
        .iter()
        .find(|m| m.as_arr()[0].as_str() == "bar")
        .unwrap_or_else(|| panic!("{r:?}"))
        .as_arr();
    let hz = row[2].as_arr();
    for (got, want) in [(hz[0].as_f64(), f1), (hz[1].as_f64(), f2)] {
        assert!(
            (got / want - 1.).abs() <= 0.01,
            "mode {got} Hz, want {want}"
        );
    }
}

#[test]
fn pink_and_brown_noise_fall_3_and_6_db_per_octave_in_power_per_bin() {
    // Pink has equal power per octave, so the slope shows in the mean power per FFT bin (band power
    // over its bin count): -10 log10(2) = -3.01 dB/oct for pink (1/f), -6.02 for brown (1/f^2).
    let dir = TempDir::new("w3i_noise");
    let edges: Vec<f64> = (0..8).map(|k| 125. * 2f64.powf(k as f64 - 0.5)).collect();
    let bands = edges
        .iter()
        .map(f64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    for (color, want, tol) in [("pink", -3.01, 0.5), ("brown", -6.02, 0.7)] {
        let r = preview(
            dir.path(),
            &format!(
                r#"{{"op":"sound","duration_s":10,"master":{{"limiter_db":null}},"meter":{{"hop_s":10,"bands_hz":[{bands}]}},"layers":[{{"id":"n","source":{{"noise":"{color}"}},"gain_db":-20}}]}}"#
            ),
        );
        let cols = r.get("meter_cols").as_arr();
        // the band below edges[0] follows centroid_hz; octave k is the next column + k
        let first = cols
            .iter()
            .position(|c| c.as_str() == "centroid_hz")
            .unwrap()
            + 2;
        let row = r.get("meter").as_arr()[0].as_arr();
        let per_bin: Vec<f64> = (0..7)
            .map(|k| {
                let bins = (0..=1024)
                    .map(|b| b as f64 * 48000. / 2048.)
                    .filter(|&f| edges[k] <= f && f < edges[k + 1])
                    .count();
                row[first + k].as_f64() - 10. * (bins as f64).log10()
            })
            .collect();
        let mean = per_bin.iter().sum::<f64>() / 7.;
        let slope = (0..7)
            .map(|k| (k as f64 - 3.) * (per_bin[k] - mean))
            .sum::<f64>()
            / 28.;
        assert!(
            (slope - want).abs() <= tol,
            "{color}: {slope} dB/oct {per_bin:?}"
        );
    }
}

#[test]
fn distance_halves_pressure_per_doubling_and_delays_by_the_speed_of_sound() {
    let dir = TempDir::new("w3i_distance");
    let at = |id: &str, d: f64| {
        format!(
            r#"{{"id":"{id}","source":{{"osc":"sine","hz":1000}},"gain_db":-6,"space":{{"distance_m":{d},"air_k":0}}}}"#
        )
    };
    let r = preview(
        dir.path(),
        &format!(
            r#"{{"op":"sound","duration_s":1,"layers":[{},{}]}}"#,
            at("near", 2.),
            at("far", 4.)
        ),
    );
    let got = layer(&r, "near", "peak_db").as_f64() - layer(&r, "far", "peak_db").as_f64();
    // 1/d: 20 log10(2); each peak is rounded to 0.1 dB
    assert!((got - 20. * 2f64.log10()).abs() <= 0.15, "{got} dB");

    // 343 m at 343 m/s: the burst starting at 0 s arrives at 1 s
    let (_, x, sr) = render(
        dir.path(),
        "far.wav",
        r#"{"op":"sound","duration_s":1.5,"layers":[{"id":"far","source":{"noise":"white"},"env":{"a":0.0001,"d":0.05,"s":0},"at_s":0,"gain_db":40,"space":{"distance_m":343,"air_k":0}}]}"#,
    );
    let onset = x.iter().position(|f| f[0] != 0. || f[1] != 0.).unwrap() as f64 / sr;
    assert!((onset - 1.).abs() <= 0.001, "onset {onset} s");
}

#[test]
fn a_passing_source_is_heard_doppler_shifted() {
    // car at 34.3 m/s along x, 10 m in front of a camera at the origin, passing at t = 10 s; a tone
    // emitted at t_e reaches the camera at t_r = t_e + d(t_e)/c, at f c / (c + v_r) (v_r + receding)
    let dir = TempDir::new("w3i_doppler");
    let (c, v, f) = (343., 34.3, 1000.);
    let pos = move |t: f64| [-343. + v * t, 0., -10.];
    let path = dir.path().join("pass.json");
    trajectory(&path, 10., 201, pos);
    let (_, x, sr) = render(
        dir.path(),
        "pass.wav",
        &format!(
            r#"{{"op":"sound","duration_s":20,"shots":[{{"trajectory":"{}"}}],"layers":[{{"id":"car","follow":"car","source":{{"osc":"sine","hz":{f}}},"gain_db":20,"space":{{"air_k":0}}}}]}}"#,
            esc_path(&path)
        ),
    );
    let heard = |t_r: f64| {
        let mut t_e = t_r;
        for _ in 0..20 {
            let [px, _, pz] = pos(t_e);
            t_e = t_r - px.hypot(pz) / c;
        }
        let [px, _, pz] = pos(t_e);
        f * c / (c + px * v / px.hypot(pz))
    };
    let x = mid(&x);
    for (from, want) in [(2., heard(3.)), (16., heard(17.))] {
        let span = &x[(from * sr) as usize..((from + 2.) * sr) as usize];
        let got = crossings(span) as f64 / 4.;
        assert!(
            (got - want).abs() <= 5.,
            "[{from}, {}) s: {got} Hz, want {want}",
            from + 2.
        );
    }
}

#[test]
fn events_start_voices_at_their_video_time() {
    let dir = TempDir::new("w3i_events");
    let hit = r#"{"id":"hit","on":{"match":"hit"},"source":{"noise":"white"},"env":{"a":0.001,"d":0.1,"s":0}}"#;
    let times = |r: &Val| -> Vec<f64> {
        let c = r
            .get("event_cols")
            .as_arr()
            .iter()
            .position(|c| c.as_str() == "t_s")
            .unwrap();
        r.get("events")
            .as_arr()
            .iter()
            .map(|e| e.as_arr()[c].as_f64())
            .collect()
    };
    let r = preview(
        dir.path(),
        &format!(
            r#"{{"op":"sound","duration_s":2,"shots":[{{"events":[{{"trigger_id":"hit","video_s":0.5}},{{"trigger_id":"hit","video_s":1.5}},{{"trigger_id":"x","video_s":1}}]}}],"layers":[{hit}]}}"#
        ),
    );
    assert_eq!(layer(&r, "hit", "voices").as_f64(), 2.);
    assert_eq!(times(&r), [0.5, 1.5]);
    // frame 36 of a shot whose first rendered frame is 12, at 24 fps: (36 - 12) / 24 = 1 s
    let r = preview(
        dir.path(),
        &format!(
            r#"{{"op":"sound","duration_s":2,"shots":[{{"events":{{"fps":24,"start_frame":12,"events":[{{"trigger_id":"hit","frame":36}}]}}}}],"layers":[{hit}]}}"#
        ),
    );
    assert_eq!(times(&r), [1.]);
}

#[test]
fn limiter_keeps_four_full_scale_sines_under_its_ceiling() {
    let dir = TempDir::new("w3i_limiter");
    let layers = [220., 330., 440., 550.]
        .map(|hz| format!(r#"{{"id":"s{hz}","source":{{"osc":"sine","hz":{hz}}}}}"#))
        .join(",");
    let r = preview(
        dir.path(),
        &format!(r#"{{"op":"sound","duration_s":1,"layers":[{layers}]}}"#),
    );
    let t = r.get("total");
    assert_eq!(t.get("clip_n").as_f64(), 0., "{t:?}");
    assert!(t.get("peak_db").as_f64() <= -0.95, "{t:?}");
    assert!(t.get("gr_max_db").as_f64() > 0., "{t:?}");
    let r = preview(
        dir.path(),
        &format!(
            r#"{{"op":"sound","duration_s":1,"master":{{"limiter_db":null}},"layers":[{layers}]}}"#
        ),
    );
    assert!(r.get("total").get("clip_n").as_f64() > 0., "{r:?}");
}

#[test]
fn same_request_same_bytes_and_a_new_layer_leaves_the_others_alone() {
    let dir = TempDir::new("w3i_seed");
    let a = r#"{"id":"a","preset":"rain","gain_db":-12}"#;
    let b = r#"{"id":"b","preset":"footstep","at_s":[0.1,0.4,0.7]}"#;
    let job = format!(r#"{{"op":"sound","duration_s":1,"seed":7,"layers":[{a},{b}]}}"#);
    let one = render(dir.path(), "one.wav", &job);
    let two = render(dir.path(), "two.wav", &job);
    assert_eq!(one.1, two.1, "identical samples");
    assert_eq!(
        fs::read(dir.path().join("one.wav")).unwrap(),
        fs::read(dir.path().join("two.wav")).unwrap()
    );
    // a's noise comes from hash(seed, "a", voice), so b does not move a's own measurements
    let meter = |layers: &str| {
        preview(
            dir.path(),
            &format!(
                r#"{{"op":"sound","duration_s":1,"seed":7,"meter":{{"per_layer":true}},"layers":[{layers}]}}"#
            ),
        )
    };
    let solo = meter(a);
    let both = meter(&format!("{a},{b}"));
    assert_eq!(
        solo.get("layers").as_arr()[0],
        both.get("layers").as_arr()[0]
    );
    // per_layer columns close the row, one per layer in layers order
    let col = |r: &Val, n: usize| r.get("meter_cols").as_arr().len() - n;
    let (cs, cb) = (col(&solo, 1), col(&both, 2));
    let (rs, rb) = (solo.get("meter").as_arr(), both.get("meter").as_arr());
    assert_eq!(rs.len(), rb.len());
    for (s, b) in rs.iter().zip(rb) {
        assert_eq!(s.as_arr()[cs], b.as_arr()[cb], "{solo:?}\n{both:?}");
    }
}

#[test]
fn formants_sit_where_the_vocal_tract_puts_them() {
    // Formant filter gain = output / source at each harmonic of a strictly periodic glottal source
    // (f0 50 Hz, no jitter, shimmer or breath; 50 whole periods in [0.5, 1.5) s). Expected centres:
    // F1 = (300 + open 450) 0.17/L, F2 = (900 + front 1300) 0.17/L, F3 = 5 c / (4 L), c = 340 m/s
    // (0.17 m: 525, 1550, 2500 Hz; a 0.34 m tract halves them).
    let dir = TempDir::new("w3i_formant");
    let voice = |name: &str, chain: &str| {
        let (_, x, sr) = render(
            dir.path(),
            name,
            &format!(
                r#"{{"op":"sound","duration_s":2,"master":{{"limiter_db":null}},"layers":[{{"id":"v","source":{{"glottal":{{"f0":50,"oq":0.65,"jitter_pct":0,"shimmer_db":0,"breath":0}}}},"chain":[{chain}],"gain_db":-12}}]}}"#
            ),
        );
        let x = mid(&x[(0.5 * sr) as usize..(1.5 * sr) as usize]);
        (1..=70)
            .map(|h| {
                let w = TAU * 50. * h as f64 / sr;
                let (re, im) = x.iter().enumerate().fold((0., 0.), |(re, im), (n, v)| {
                    (re + v * (w * n as f64).cos(), im - v * (w * n as f64).sin())
                });
                re.hypot(im)
            })
            .collect::<Vec<f64>>()
    };
    let source = voice("source.wav", "");
    let floor = source.iter().cloned().fold(0., f64::max) * 1e-3;
    for tract in [0.17, 0.34] {
        let s = 0.17 / tract;
        let out = voice(
            &format!("tract{tract}.wav"),
            &format!(r#"{{"formant":{{"tract_m":{tract},"open":0.5,"front":0.5}}}}"#),
        );
        let want = [525. * s, 1550. * s, 5. * 340. / (4. * tract)];
        let windows = [
            (300. * s, 1000. * s),
            (1000. * s, 2000. * s),
            (2000. * s, 3000. * s),
        ];
        for (want, (lo, hi)) in want.into_iter().zip(windows) {
            let peak = (1..=70)
                .map(|h| (50. * h as f64, h - 1))
                .filter(|&(f, h)| lo <= f && f < hi && source[h] > floor)
                .max_by(|a, b| (out[a.1] / source[a.1]).total_cmp(&(out[b.1] / source[b.1])))
                .unwrap()
                .0;
            assert!(
                (peak / want - 1.).abs() <= 0.1,
                "tract {tract} m: peak {peak} Hz in [{lo}, {hi}), want {want}"
            );
        }
    }
}

#[test]
fn level_scales_a_layer_to_its_loudness() {
    let dir = TempDir::new("w3i_level");
    let r = preview(
        dir.path(),
        r#"{"op":"sound","duration_s":3,"layers":[{"id":"bed","source":{"noise":"pink"},"level":{"lufs":-30}}]}"#,
    );
    assert!(
        (layer(&r, "bed", "lufs_i").as_f64() + 30.).abs() <= 0.2,
        "{r:?}"
    );
    assert_ne!(layer(&r, "bed", "gain_applied_db").as_f64(), 0., "{r:?}");
}

#[test]
fn dry_run_measures_what_the_real_run_writes() {
    let dir = TempDir::new("w3i_dry");
    let out = dir.path().join("hit.wav");
    let job = format!(
        r#"{{"op":"sound","output":"{}","duration_s":1,"layers":[{{"id":"a","preset":"impact","at_s":0.2}}]}}"#,
        esc_path(&out)
    );
    let dry = run_cli_checked(
        dir.path(),
        None,
        &job.replacen('{', r#"{"dry_run":true,"#, 1),
    );
    assert!(!out.exists(), "a dry run writes nothing");
    let real = run_cli_checked(dir.path(), None, &job);
    assert!(out.exists());
    assert_eq!(
        dry.get("result").get("preview").get("total"),
        real.get("result").get("total")
    );
}

#[test]
fn refusals_name_the_field_and_the_choices() {
    let dir = TempDir::new("w3i_refuse");
    let e = refused(
        r#"{"op":"sound","dry_run":true,"duration_s":1,"layers":[{"id":"a","preset":"roar"}]}"#,
    );
    assert!(
        e.contains("layers[0].preset") && e.contains("voice_roar"),
        "{e}"
    );

    let e = refused(
        r#"{"op":"sound","dry_run":true,"duration_s":1,"layers":[{"id":"music","source":{"noise":"pink"},"duck":{"by":["voice"]}},{"id":"voice","source":{"noise":"white"},"duck":{"by":["music"]}}]}"#,
    );
    assert!(
        e.contains("duck") && e.contains("music") && e.contains("voice"),
        "{e}"
    );

    let path = dir.path().join("t.json");
    trajectory(&path, 24., 3, |_| [0., 0., -5.]);
    let e = refused(&format!(
        r#"{{"op":"sound","dry_run":true,"duration_s":1,"shots":[{{"trajectory":"{}"}}],"layers":[{{"id":"a","follow":"ghost","source":{{"noise":"pink"}}}}]}}"#,
        esc_path(&path)
    ));
    assert!(e.contains("ghost") && e.contains("car"), "{e}");

    // one continuous voice, no trajectory: nothing gives the length
    let e = refused(
        r#"{"op":"sound","dry_run":true,"layers":[{"id":"bed","source":{"noise":"pink"}}]}"#,
    );
    assert!(e.contains("duration_s"), "{e}");
}

#[test]
fn edit_lists_its_audio_sources_and_meters_its_output() {
    let dir = TempDir::new("w3i_edit");
    let d = dir.path();
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let (sound, _, _) = render(
        d,
        "track.wav",
        r#"{"op":"sound","duration_s":2,"layers":[{"id":"t","source":{"osc":"sine","hz":1000},"gain_db":-17}]}"#,
    );
    // a 1 s clip with its own audio stream, which audio_tracks replace
    fs::write(d.join("clip.rgb"), vec![40u8; 64 * 64 * 3 * 30]).unwrap();
    let made = Command::new("ffmpeg")
        .current_dir(d)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-s",
            "64x64",
            "-r",
            "30",
            "-i",
            "clip.rgb",
            "-i",
            "track.wav",
            "-c:v",
            "mpeg4",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
            "-y",
            "clip.mp4",
        ])
        .status()
        .unwrap();
    assert!(made.success());
    let r = run_cli_checked(
        d,
        None,
        r#"{"op":"edit","output":"out.mp4","clips":[{"video":"clip.mp4"}],"audio_tracks":[{"audio":"track.wav"}],"audio_meter":true}"#,
    );
    let r = r.get("result");
    let from: Vec<&str> = r
        .get("audio_sources")
        .get("rows")
        .as_arr()
        .iter()
        .map(|row| row.as_arr()[0].as_str())
        .collect();
    assert_eq!(from, ["audio_tracks.0"], "{r:?}");
    let got = r.get("audio_meter").get("total").get("lufs_i").as_f64();
    let want = sound.get("total").get("lufs_i").as_f64();
    assert!(
        (got - want).abs() <= 1.,
        "edit {got} LUFS, sound {want} LUFS"
    );
}

/// Peak of layer `s` in dB, `-inf` for a silent (null) one.
fn peak(r: &Val) -> f64 {
    match layer(r, "s", "peak_db") {
        Val::Null => f64::NEG_INFINITY,
        v => v.as_f64(),
    }
}

#[test]
fn a_resonator_on_a_followed_actor_sounds() {
    let dir = TempDir::new("w3i_follow_modal");
    let steel = r#"{"modal":{"shape":"plate","material":"steel","size_m":0.3}}"#;
    let bubbles = r#""preset":"bubbles""#.to_owned();
    let scrape = r#""preset":"scrape""#.to_owned();
    let driven = format!(r#""source":{{"noise":"pink"}},"chain":[{steel}],"gain_db":-40"#);
    let struck = format!(r#""source":{steel}"#);
    let run = |v: f64, body: &str| {
        let path = dir.path().join(format!("v{v}.json"));
        trajectory(&path, 30., 90, |t| [1. + v * t, 0., -2.]);
        peak(&preview(
            dir.path(),
            &format!(
                r#"{{"op":"sound","duration_s":3,"shots":[{{"trajectory":"{}"}}],"layers":[{{"id":"s","follow":"car",{body}}}]}}"#,
                esc_path(&path)
            ),
        ))
    };
    for body in [&bubbles, &scrape, &driven, &struck] {
        let p = run(1., body);
        assert!(p > -60., "{body} at 1 m/s: {p} dB");
    }
    // A resonator driven by its input does not need speed; a strike and friction do.
    for body in [&bubbles, &driven] {
        let p = run(0., body);
        assert!(p > -60., "{body} at rest: {p} dB");
    }
    for body in [&scrape, &struck] {
        let p = run(0., body);
        assert!(p < -80., "{body} at rest: {p} dB");
    }
    // The strike has the speed the actor starts with: 12 dB for four times the speed.
    let step = run(4., &struck) - run(1., &struck);
    assert!((9. ..15.).contains(&step), "1 to 4 m/s: {step} dB");
}

#[test]
fn a_scrape_gets_louder_with_speed_and_stays_under_the_limiter() {
    let dir = TempDir::new("w3i_scrape");
    for seed in 0..3 {
        let mut last = f64::NEG_INFINITY;
        for v in [0.1, 0.5, 1., 2., 3., 5., 10.] {
            let r = preview(
                dir.path(),
                &format!(
                    r#"{{"op":"sound","duration_s":2,"seed":{seed},"shots":[{{"events":[{{"name":"e","video_s":0.2,"speed_mps":{v}}}]}}],"layers":[{{"id":"s","preset":"scrape","on":{{"match":"e"}},"length_s":1}}]}}"#
                ),
            );
            let p = peak(&r);
            assert!(p <= -1., "{v} m/s: layer peak {p} dB");
            let gr = r.get("total").get("gr_max_db").as_f64();
            assert_eq!(gr, 0., "{v} m/s: the limiter works by {gr} dB");
            let l = r.get("total").get("lufs_i").as_f64();
            // The plate's lowest mode answers most near 3 m/s, so the level levels off above it.
            assert!(
                l > if v > 3. { last - 6. } else { last + 1. },
                "{v} m/s: {l} LUFS after {last}"
            );
            last = l.max(last);
        }
    }
}

#[test]
fn saturated_presets_carry_no_dc() {
    let dir = TempDir::new("w3i_dc");
    let run = |name: &str, body: &str| {
        let (r, x, sr) = render(
            dir.path(),
            &format!("{name}.wav"),
            &format!(r#"{{"op":"sound","duration_s":4,"layers":[{{"id":"s",{body}}}]}}"#),
        );
        let x = mid(&x[sr as usize..]);
        (peak(&r), x.iter().sum::<f64>() / (2 * x.len()) as f64)
    };
    // 800, 3400 and 6000 rpm
    for hz in [26.67, 113., 200.] {
        let (p, dc) = run(
            &format!("engine{hz}"),
            &format!(
                r#""preset":"engine_combustion","parts":{{"firing":{{"source":{{"osc":"pulse","duty":0.15,"hz":{hz}}}}}}}"#
            ),
        );
        assert!(dc.abs() < 0.01, "engine at {hz} Hz: mean {dc}");
        // -3.0 dB before the mean was removed
        assert!((-6. ..=-3.).contains(&p), "engine at {hz} Hz: {p} dB");
    }
    let (p, dc) = run("hum", r#""preset":"electric_hum""#);
    assert!(dc.abs() < 0.001, "hum: mean {dc}");
    assert!((-6. ..=-3.).contains(&p), "hum: {p} dB");
}
