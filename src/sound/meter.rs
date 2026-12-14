//! Audio measurement for `sound` results and `edit` `audio_meter`: ITU-R BS.1770-4 loudness
//! (K-weighting, 400 ms momentary, gated integrated), sample peak, RMS, clipped samples, and a
//! 2048-point spectrum (band energies, centroid) per meter row; silence spans.
use crate::{gate::round1, json::*, motion_diff::round2};

const FFT_N: usize = 2048;
const HALF: usize = FFT_N / 2;
/// Floor of every dB value: below it (digital silence) a level, and the centroid of that span, is None.
const FLOOR_DB: f64 = -120.;
pub(crate) const BANDS_HZ: [f64; 4] = [60., 250., 2000., 6000.];
pub(crate) const SILENCE_DB: f64 = -60.;
pub(crate) const SILENCE_MIN_S: f64 = 0.25;

/// Default meter row length: duration / 32, at least 0.25 s, on a 0.05 s grid.
pub(crate) fn default_hop_s(duration_s: f64) -> f64 {
    ((duration_s / 32.).max(0.25) * 20.).round() / 20.
}

fn db(power: f64) -> Option<f64> {
    Some(10. * power.log10()).filter(|&d| d > FLOOR_DB)
}

/// BS.1770 loudness of a K-weighted mean square summed over channels.
fn lufs(power: f64) -> Option<f64> {
    Some(10. * power.log10() - 0.691).filter(|&d| d > FLOOR_DB)
}

#[derive(Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    s: [f64; 2],
}

impl Biquad {
    /// Transposed direct form II.
    fn tick(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.s[0];
        self.s[0] = self.b[1] * x - self.a[0] * y + self.s[1];
        self.s[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// BS.1770-4 K-weighting at any rate: bilinear transforms of the analog high shelf and high-pass
/// whose 48 kHz images are the standard's coefficients (libebur128's prototype constants).
fn k_weighting(sr: f64) -> [Biquad; 2] {
    let (f0, gain_db, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
    let k = (std::f64::consts::PI * f0 / sr).tan();
    let vh = 10f64.powf(gain_db / 20.);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1. + k / q + k * k;
    let shelf = Biquad {
        b: [
            (vh + vb * k / q + k * k) / a0,
            2. * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
        ],
        a: [2. * (k * k - 1.) / a0, (1. - k / q + k * k) / a0],
        s: [0.; 2],
    };
    let (f0, q) = (38.13547087602444, 0.5003270373238773);
    let k = (std::f64::consts::PI * f0 / sr).tan();
    let a0 = 1. + k / q + k * k;
    let high_pass = Biquad {
        b: [1., -2., 1.],
        a: [2. * (k * k - 1.) / a0, (1. - k / q + k * k) / a0],
        s: [0.; 2],
    };
    [shelf, high_pass]
}

/// One-sided power spectrum of 2048 real samples: Hann window, a 1024-point complex FFT of the
/// even/odd sample pairs, then the split into bins 0..=1024.
struct Spectrum {
    hann: Vec<f64>,
    /// e^(-2 pi i m / 2048) for m < 1024: the even/odd split.
    tw: Vec<(f64, f64)>,
    /// e^(-2 pi i k / 2h) for k < h, for h = 1, 2, .. 512 in turn: one contiguous run per stage.
    stage_tw: Vec<(f64, f64)>,
    rev: Vec<usize>,
    x: Vec<f64>,
    z: Vec<(f64, f64)>,
    /// Scales `sum c_k |X_k|^2` to the mean square of the frame: 1 / (N sum w^2).
    norm: f64,
}

impl Spectrum {
    fn new() -> Self {
        let tau = std::f64::consts::TAU;
        let hann: Vec<f64> = (0..FFT_N)
            .map(|i| 0.5 - 0.5 * (tau * i as f64 / FFT_N as f64).cos())
            .collect();
        let norm = 1. / (FFT_N as f64 * hann.iter().map(|w| w * w).sum::<f64>());
        let unit = |k: usize, n: usize| {
            let (s, c) = (-tau * k as f64 / n as f64).sin_cos();
            (c, s)
        };
        Self {
            hann,
            tw: (0..HALF).map(|m| unit(m, FFT_N)).collect(),
            stage_tw: (0..HALF.trailing_zeros())
                .flat_map(|s| (0..1 << s).map(move |k| unit(k, 2 << s)))
                .collect(),
            rev: (0..HALF)
                .map(|i| i.reverse_bits() >> (usize::BITS - HALF.trailing_zeros()))
                .collect(),
            x: vec![0.; FFT_N],
            z: vec![(0., 0.); HALF],
            norm,
        }
    }

    /// `older` then `newer` are the frame in time order; `out[k]` = c_k |X_k|^2 * norm with
    /// c = 1 at bins 0 and 1024, else 2, so `out` sums to the frame's windowed mean square.
    fn power(&mut self, older: &[f64], newer: &[f64], out: &mut [f64]) {
        self.x[..older.len()].copy_from_slice(older);
        self.x[older.len()..].copy_from_slice(newer);
        for (i, pair) in self.x.as_chunks::<2>().0.iter().enumerate() {
            self.z[self.rev[i]] = (pair[0] * self.hann[2 * i], pair[1] * self.hann[2 * i + 1]);
        }
        let mut half = 1;
        while half < HALF {
            let tw = &self.stage_tw[half - 1..2 * half - 1];
            for block in self.z.chunks_exact_mut(2 * half) {
                let (lo, hi) = block.split_at_mut(half);
                for ((a, b), &(wr, wi)) in lo.iter_mut().zip(hi).zip(tw) {
                    let t = (wr * b.0 - wi * b.1, wr * b.1 + wi * b.0);
                    *b = (a.0 - t.0, a.1 - t.1);
                    *a = (a.0 + t.0, a.1 + t.1);
                }
            }
            half *= 2;
        }
        for (k, o) in out.iter_mut().enumerate() {
            let zk = self.z[k % HALF];
            let zc = self.z[(HALF - k) % HALF];
            // even-sample spectrum (zk + conj zc) / 2, odd-sample spectrum (zk - conj zc) / 2i
            let even = ((zk.0 + zc.0) * 0.5, (zk.1 - zc.1) * 0.5);
            let odd = ((zk.1 + zc.1) * 0.5, (zc.0 - zk.0) * 0.5);
            let w = if k < HALF { self.tw[k] } else { (-1., 0.) };
            let re = even.0 + w.0 * odd.0 - w.1 * odd.1;
            let im = even.1 + w.0 * odd.1 + w.1 * odd.0;
            let c = if k == 0 || k == HALF { 1. } else { 2. };
            *o = c * (re * re + im * im) * self.norm;
        }
    }
}

struct Row {
    peak: f64,
    /// Largest momentary (400 ms) K-weighted power of the windows centred in the row.
    momentary: f64,
    /// Summed frame power per band, divided by `frames` when reported.
    bands: Vec<f64>,
    /// Power-weighted frequency sum and power sum of the row's frames.
    centroid: [f64; 2],
    frames: usize,
}

/// Streaming meter of stereo frames. Rows are `hop_s` long from t = 0; a 400 ms loudness window
/// and a 2048-sample FFT frame belong to the row holding their centre (frames every
/// min(1024 samples, row length), one at each row start); parts of a window or frame outside the
/// signal count as silence.
pub(crate) struct Meter {
    sr: f64,
    hop_n: usize,
    bands_hz: Vec<f64>,
    band_of: Vec<usize>,
    k: [[Biquad; 2]; 2],
    /// K-weighted power summed over channels, last 400 ms, a ring written at `win_at`.
    win: Vec<f64>,
    win_at: usize,
    win_sum: f64,
    win_n: usize,
    /// 100 ms: a gating block ends every step; `step_left` samples to the next end.
    step: usize,
    step_left: usize,
    blocks: Vec<f64>,
    /// Row of the current momentary window centre and the sample where that row ends.
    centre_row: usize,
    centre_row_end: usize,
    /// Frames pushed.
    n: usize,
    peak: f64,
    sum_sq: f64,
    clip_n: usize,
    max_momentary: f64,
    quiet_below: f64,
    silence_min: usize,
    quiet_from: Option<usize>,
    silence: Vec<(usize, usize)>,
    spectrum: Spectrum,
    /// Mid (L+R)/2, last 2048 samples, a ring.
    mid: Vec<f64>,
    mid_n: usize,
    next_frame: usize,
    frame_hop: usize,
    power: Vec<f64>,
    rows: Vec<Row>,
}

pub(crate) struct MeterOut {
    pub peak_db: Option<f64>,
    /// None: every 400 ms block is under the BS.1770 absolute gate (-70 LUFS)
    pub lufs_i: Option<f64>,
    pub lufs_max_m: Option<f64>,
    pub rms_db: Option<f64>,
    pub clip_n: usize,
    /// None while the peak is
    pub centroid_hz: Option<f64>,
    /// `t_s, lufs_m, peak_db, centroid_hz`, then one dB value per band (below `bands_hz[0]`,
    /// between edges, above the last edge).
    pub rows: Vec<Vec<Option<f64>>>,
    pub silence: Vec<(f64, f64)>,
    pub bands_hz: Vec<f64>,
}

impl Meter {
    pub(crate) fn new(
        sr: u32,
        hop_s: f64,
        bands_hz: &[f64],
        silence_db: f64,
        silence_min_s: f64,
    ) -> Self {
        let sr = f64::from(sr);
        let hop_n = ((hop_s * sr).round() as usize).max(1);
        let step = (0.1 * sr).round() as usize;
        Self {
            sr,
            hop_n,
            bands_hz: bands_hz.to_vec(),
            band_of: (0..=HALF)
                .map(|k| {
                    let f = k as f64 * sr / FFT_N as f64;
                    bands_hz.iter().filter(|&&e| f >= e).count()
                })
                .collect(),
            k: [k_weighting(sr), k_weighting(sr)],
            win: vec![0.; 4 * step],
            win_at: 0,
            win_sum: 0.,
            win_n: 0,
            step,
            step_left: step,
            blocks: vec![],
            centre_row: 0,
            centre_row_end: hop_n,
            n: 0,
            peak: 0.,
            sum_sq: 0.,
            clip_n: 0,
            max_momentary: 0.,
            quiet_below: 10f64.powf((silence_db + 0.691) / 10.),
            silence_min: (silence_min_s * sr).round() as usize,
            quiet_from: None,
            silence: vec![],
            spectrum: Spectrum::new(),
            mid: vec![0.; FFT_N],
            mid_n: 0,
            next_frame: 0,
            frame_hop: hop_n.min(HALF),
            power: vec![0.; HALF + 1],
            rows: vec![],
        }
    }

    pub(crate) fn push(&mut self, f: [f32; 2]) {
        let [l, r] = f.map(f64::from);
        if self.n == self.rows.len() * self.hop_n {
            self.rows.push(Row {
                peak: 0.,
                momentary: 0.,
                bands: vec![0.; self.bands_hz.len() + 1],
                centroid: [0.; 2],
                frames: 0,
            });
        }
        self.n += 1;
        let peak = l.abs().max(r.abs());
        self.peak = self.peak.max(peak);
        self.sum_sq += l * l + r * r;
        self.clip_n += usize::from(l.abs() > 1.) + usize::from(r.abs() > 1.);
        if let Some(row) = self.rows.last_mut() {
            row.peak = row.peak.max(peak);
        }
        let [kl, kr] = &mut self.k;
        let wl = kl.iter_mut().fold(l, |x, f| f.tick(x));
        let wr = kr.iter_mut().fold(r, |x, f| f.tick(x));
        self.loudness(wl * wl + wr * wr);
        self.spectral(0.5 * (l + r));
    }

    /// One sample of K-weighted power into the 400 ms window: zeros past the end while finishing.
    fn loudness(&mut self, z: f64) {
        let w = self.win.len();
        self.win_sum += z - self.win[self.win_at];
        self.win[self.win_at] = z;
        self.win_at += 1;
        if self.win_at == w {
            self.win_at = 0;
            // re-summed once per window length so the running sum carries no drift
            self.win_sum = self.win.iter().sum();
        }
        self.win_n += 1;
        let p = self.win_sum / w as f64;
        self.step_left -= 1;
        if self.step_left == 0 {
            self.step_left = self.step;
            if self.win_n >= w && self.win_n <= self.n {
                self.blocks.push(p);
            }
        }
        self.max_momentary = self.max_momentary.max(p);
        let Some(c) = self.win_n.checked_sub(w / 2).filter(|&c| c < self.n) else {
            return;
        };
        if c == self.centre_row_end {
            self.centre_row += 1;
            self.centre_row_end += self.hop_n;
        }
        let row = &mut self.rows[self.centre_row];
        row.momentary = row.momentary.max(p);
        if p < self.quiet_below {
            self.quiet_from.get_or_insert(c);
        } else if let Some(from) = self.quiet_from.take()
            && c - from >= self.silence_min
        {
            self.silence.push((from, c));
        }
    }

    /// One mid sample into the FFT ring; analyses the frame centred at `next_frame` once complete.
    fn spectral(&mut self, x: f64) {
        self.mid[self.mid_n % FFT_N] = x;
        self.mid_n += 1;
        let Some(c) = self
            .mid_n
            .checked_sub(HALF)
            .filter(|&c| c == self.next_frame && c < self.n)
        else {
            return;
        };
        let row_end = (c / self.hop_n + 1) * self.hop_n;
        self.next_frame = (c + self.frame_hop).min(row_end);
        let oldest = self.mid_n % FFT_N;
        self.spectrum
            .power(&self.mid[oldest..], &self.mid[..oldest], &mut self.power);
        let bin_hz = self.sr / FFT_N as f64;
        let row = &mut self.rows[c / self.hop_n];
        for (k, &p) in self.power.iter().enumerate() {
            row.bands[self.band_of[k]] += p;
            row.centroid[0] += k as f64 * bin_hz * p;
            row.centroid[1] += p;
        }
        row.frames += 1;
    }

    pub(crate) fn finish(mut self) -> MeterOut {
        for _ in 0..(self.win.len() / 2).max(HALF) {
            self.loudness(0.);
            self.spectral(0.);
        }
        if let Some(from) = self.quiet_from
            && self.n - from >= self.silence_min
        {
            self.silence.push((from, self.n));
        }
        let loud: Vec<f64> = self
            .blocks
            .iter()
            .copied()
            .filter(|&p| lufs(p).is_some_and(|l| l > -70.))
            .collect();
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let lufs_i = if loud.is_empty() {
            None
        } else {
            let relative = lufs(mean(&loud)).unwrap_or(FLOOR_DB) - 10.;
            let gated: Vec<f64> = loud
                .into_iter()
                .filter(|&p| lufs(p).is_some_and(|l| l > relative))
                .collect();
            lufs(mean(&gated))
        };
        // a spectrum of numerical residue has no meaningful centre: None where the peak is
        let centroid =
            |c: [f64; 2], peak: Option<f64>| peak.map(|_| c[0] / c[1]).filter(|x| x.is_finite());
        let total = self
            .rows
            .iter()
            .fold([0.; 2], |a, r| [a[0] + r.centroid[0], a[1] + r.centroid[1]]);
        let sr = self.sr;
        let rows = self
            .rows
            .iter()
            .enumerate()
            .map(|(k, r)| {
                let peak = db(r.peak * r.peak);
                let mut v = vec![
                    Some((k * self.hop_n) as f64 / sr),
                    lufs(r.momentary),
                    peak,
                    centroid(r.centroid, peak),
                ];
                v.extend(r.bands.iter().map(|b| db(b / r.frames as f64)));
                v
            })
            .collect();
        let peak_db = db(self.peak * self.peak);
        MeterOut {
            peak_db,
            lufs_i,
            lufs_max_m: lufs(self.max_momentary),
            rms_db: db(self.sum_sq / (2 * self.n).max(1) as f64),
            clip_n: self.clip_n,
            centroid_hz: centroid(total, peak_db),
            rows,
            silence: self
                .silence
                .iter()
                .map(|&(a, b)| (a as f64 / sr, b as f64 / sr))
                .collect(),
            bands_hz: self.bands_hz,
        }
    }
}

impl MeterOut {
    /// `total`, `meter_cols`, dense `meter` rows, `silence_s` (only when non-empty); dB at 0.1,
    /// Hz at 1, s at 0.01; null = below -120 dB (and the centroid of such a span).
    pub(crate) fn json(&self) -> J {
        let hz = |x: Option<f64>| x.map_or(J::Null, |x| J::Num(x.round()));
        let dbj = |x: Option<f64>| x.map_or(J::Null, |x| J::Num(round1(x)));
        let mut cols = vec![st("t_s"), st("lufs_m"), st("peak_db"), st("centroid_hz")];
        // named by the upper edge: Hz below 1 kHz, kHz to 0.1 above
        cols.extend(self.bands_hz.iter().map(|&e| {
            st(&if e >= 1000. {
                format!("b{}k", (e / 100.).round() / 10.)
            } else {
                format!("b{}", e.round())
            })
        }));
        cols.push(st("bhi"));
        let rows = self.rows.iter().map(|r| {
            arr(r.iter().enumerate().map(|(i, &x)| match i {
                0 => x.map_or(J::Null, |x| J::Num(round2(x))),
                3 => hz(x),
                _ => dbj(x),
            }))
        });
        let mut out = obj([
            (
                "total",
                obj([
                    ("peak_db", dbj(self.peak_db)),
                    ("lufs_i", dbj(self.lufs_i)),
                    ("lufs_max_m", dbj(self.lufs_max_m)),
                    ("rms_db", dbj(self.rms_db)),
                    ("clip_n", num(self.clip_n)),
                    ("centroid_hz", hz(self.centroid_hz)),
                ]),
            ),
            ("meter_cols", arr(cols)),
            ("meter", arr(rows)),
        ]);
        if !self.silence.is_empty() {
            out["silence_s"] = arr(self
                .silence
                .iter()
                .map(|&(a, b)| nums([round2(a), round2(b)])));
        }
        out
    }
}

/// Meter of decoded audio with the default rows, bands and silence rule. One channel is measured
/// as the same signal in left and right; past two, the first two channels.
pub(crate) fn measure_pcm(pcm: &[u8], channels: usize, sr: u32) -> crate::R<J> {
    static CACHE: crate::bake_cache::BakeCache<(String, usize, u32), J> =
        crate::bake_cache::BakeCache::new();
    let stride = channels * 4;
    if stride == 0 || !pcm.len().is_multiple_of(stride) {
        return crate::fail("incomplete audio_meter frame");
    }
    let run = || {
        let duration_s = (pcm.len() / stride) as f64 / f64::from(sr);
        let mut m = Meter::new(
            sr,
            default_hop_s(duration_s),
            &BANDS_HZ,
            SILENCE_DB,
            SILENCE_MIN_S,
        );
        for block in pcm.chunks(stride * 8192) {
            crate::system::check_canceled()?;
            for frame in block.chunks_exact(stride) {
                let samples = frame.as_chunks::<4>().0;
                let sample = |i: usize| f32::from_le_bytes(samples[i]);
                m.push([sample(0), sample(channels.min(2) - 1)]);
            }
        }
        Ok(m.finish().json())
    };
    let limit = crate::system::cache_budget().shared;
    if limit == 0 {
        return run();
    }
    let key = crate::batch::sha256::stream_digest(pcm, pcm.len() as u64)?;
    let (meter, hit) = CACHE.get_or_bake((key, channels, sr), limit, run, |k, m| {
        k.0.capacity() + m.footprint()
    })?;
    crate::system::cache_event(if hit {
        "audio_meter_hit"
    } else {
        "audio_meter_miss"
    });
    Ok((*meter).clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edited_pcm_reuses_only_matching_meter_inputs() -> crate::R<()> {
        let frames = sine(48000, 440., 0.7, 0.5);
        let mut bytes: Vec<u8> = frames
            .iter()
            .flatten()
            .flat_map(|x| x.to_le_bytes())
            .collect();
        let expected = run(48000, &frames).json();
        assert_eq!(measure_pcm(&bytes, 2, 48000)?, expected);
        assert_eq!(measure_pcm(&bytes, 2, 48000)?, expected);
        bytes.fill(0);
        assert_ne!(measure_pcm(&bytes, 2, 48000)?, expected);
        assert!(measure_pcm(&bytes[1..], 2, 48000).is_err());
        Ok(())
    }

    fn sine(sr: u32, hz: f64, amp: f64, s: f64) -> Vec<[f32; 2]> {
        let n = (s * f64::from(sr)) as usize;
        (0..n)
            .map(|i| {
                let x =
                    (amp * (std::f64::consts::TAU * hz * i as f64 / f64::from(sr)).sin()) as f32;
                [x, x]
            })
            .collect()
    }

    fn run(sr: u32, frames: &[[f32; 2]]) -> MeterOut {
        let s = frames.len() as f64 / f64::from(sr);
        let mut m = Meter::new(sr, default_hop_s(s), &BANDS_HZ, SILENCE_DB, SILENCE_MIN_S);
        frames.iter().for_each(|&f| m.push(f));
        m.finish()
    }

    #[test]
    fn ebu_tech_3341_case_1_integrated_loudness() {
        // stereo 1 kHz sine at -23 dBFS (and -33 dBFS) peak per channel reads -23 (-33) LUFS
        for sr in [48000, 44100] {
            for level in [-23., -33.] {
                let out = run(sr, &sine(sr, 1000., 10f64.powf(level / 20.), 20.));
                assert!(
                    (out.lufs_i.unwrap() - level).abs() < 0.1,
                    "{sr} {level}: {}",
                    out.lufs_i.unwrap()
                );
                assert!(
                    (out.lufs_max_m.unwrap() - level).abs() < 0.1,
                    "{:?}",
                    out.lufs_max_m
                );
                assert!(
                    (out.peak_db.unwrap() - level).abs() < 0.05,
                    "{:?}",
                    out.peak_db
                );
                assert!(
                    (out.rms_db.unwrap() - (level - 3.01)).abs() < 0.05,
                    "{:?}",
                    out.rms_db
                );
            }
        }
    }

    #[test]
    fn sine_centroid_band_and_clipping() {
        let out = run(48000, &sine(48000, 440., 1., 2.));
        assert!(
            (out.centroid_hz.unwrap() - 440.).abs() < 5.,
            "{:?}",
            out.centroid_hz
        );
        assert_eq!(out.rows.len(), 8);
        for r in &out.rows {
            // columns: t, lufs_m, peak, centroid, <60, 60-250, 250-2k, 2k-6k, >6k
            let v = |k: usize| r[k].unwrap_or(f64::NEG_INFINITY);
            let band = (4..9).max_by(|&a, &b| v(a).total_cmp(&v(b))).unwrap();
            assert_eq!(band, 6, "{r:?}");
            assert!((v(6) - (-3.01)).abs() < 0.2, "{r:?}");
            assert!((v(3) - 440.).abs() < 5., "{r:?}");
        }
        assert_eq!(out.clip_n, 0);
        assert!(run(48000, &sine(48000, 440., 1.5, 1.)).clip_n > 0);
        let j = out.json();
        assert_eq!(
            j["meter_cols"].dump(),
            r#"["t_s","lufs_m","peak_db","centroid_hz","b60","b250","b2k","b6k","bhi"]"#
        );
        assert_eq!(j["silence_s"], J::Null);
    }

    #[test]
    fn silence_span_is_the_quiet_gap_less_half_a_window_each_side() {
        let mut frames = sine(48000, 440., 0.5, 1.);
        frames.extend(vec![[0f32; 2]; 48000]);
        frames.extend(sine(48000, 440., 0.5, 1.));
        let out = run(48000, &frames);
        assert_eq!(out.silence.len(), 1, "{:?}", out.silence);
        let (a, b) = out.silence[0];
        assert!((a - 1.2).abs() < 0.01 && (b - 1.8).abs() < 0.01, "{a} {b}");
        let empty = run(48000, &[]);
        assert_eq!(empty.lufs_i, None);
        assert_eq!((empty.peak_db, empty.centroid_hz), (None, None));
        assert!(empty.rows.is_empty());
    }
}
