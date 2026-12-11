use crate::{R, fail, json::*};
use std::{
    io::{BufReader, Read},
    path::Path,
    process::{Command, Stdio},
};

const RATE: usize = 22050;
const N: usize = 512;
const HOP: usize = N / 2;
const DT: f64 = HOP as f64 / RATE as f64;

fn fft(a: &mut [(f64, f64); N]) {
    for i in 0..N {
        let j = i.reverse_bits() >> (usize::BITS - N.trailing_zeros());
        if i < j {
            a.swap(i, j);
        }
    }
    let mut width = 2;
    while width <= N {
        let (si, co) = (-std::f64::consts::TAU / width as f64).sin_cos();
        for block in a.chunks_exact_mut(width) {
            let (mut x, mut y) = (1., 0.);
            for k in 0..width / 2 {
                let (r, i) = block[k + width / 2];
                let (r, i) = (x * r - y * i, x * i + y * r);
                let (u, v) = block[k];
                block[k] = (u + r, v + i);
                block[k + width / 2] = (u - r, v - i);
                (x, y) = (x * co - y * si, x * si + y * co);
            }
        }
        width *= 2;
    }
}

fn analyze(mut reader: impl Read, j: &J) -> R<J> {
    let fps = crate::tracks::rate(&j["fps"], 30.)?;
    let (min, max) = (j["min_bpm"].opt_f(60.)?, j["max_bpm"].opt_f(200.)?);
    let cap = 60. / (2. * DT);
    if min <= 0. || min >= max || max > cap {
        return fail(&format!(
            "invalid BPM range: got min_bpm {min}, max_bpm {max}; need 0 < min_bpm < max_bpm <= {}",
            cap.floor()
        ));
    }
    let sensitivity = j["sensitivity"].opt_f(1.)?;
    let (prior, prior_bpm) = (
        j["tempo_prior_weight"].opt_f(0.12)?,
        j["tempo_prior_bpm"].opt_f(120.)?,
    );
    let peak_ratio = j["energy_peak_ratio"].opt_f(0.55)?;
    let bar = j["beats_per_bar"].opt_u(4)?;
    let window: [f64; N] =
        std::array::from_fn(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / N as f64).cos());
    let mut samples = [0.; N];
    let mut previous = [0.; 6];
    let (mut flux, mut energy) = (Vec::new(), Vec::new());
    let mut count = 0;
    loop {
        crate::system::check_canceled()?;
        let mut bytes = [0u8; HOP * 4];
        let mut n = 0;
        while n < bytes.len() {
            let read = reader.read(&mut bytes[n..])?;
            if read == 0 {
                break;
            }
            n += read;
        }
        if n == 0 {
            break;
        }
        if n % 4 != 0 {
            return fail("incomplete PCM sample");
        }
        samples.copy_within(HOP.., 0);
        let mut power = 0.;
        for (dst, &b) in samples[HOP..]
            .iter_mut()
            .zip(bytes.as_chunks::<4>().0.iter())
        {
            *dst = f32::from_le_bytes(b) as f64;
            if !dst.is_finite() {
                return fail("nonfinite PCM");
            }
            power += *dst * *dst;
        }
        count += n / 4;
        let mut spectrum = std::array::from_fn(|i| (samples[i] * window[i], 0.));
        fft(&mut spectrum);
        let mut bands = [0.; 6];
        for (i, &(r, v)) in spectrum[1..N / 2].iter().enumerate() {
            let band = [3, 8, 20, 50, 110].partition_point(|&edge| i >= edge);
            bands[band] += (r * r + v * v).sqrt();
        }
        flux.push(
            (0..6)
                .map(|i| (bands[i] - previous[i]).max(0.))
                .sum::<f64>(),
        );
        previous = bands;
        energy.push(power);
    }
    let duration = count as f64 / RATE as f64;
    let len = flux.len();
    let mut peaks: Vec<usize> = vec![];
    for i in 0..len {
        if flux[i] <= 1e-8
            || i > 0 && flux[i] < flux[i - 1]
            || i + 1 < len && flux[i] <= flux[i + 1]
        {
            continue;
        }
        let mut local = flux[i.saturating_sub(16)..(i + 17).min(len)].to_vec();
        local.sort_by(f64::total_cmp);
        let threshold = (local[local.len() / 2]
            + 0.25 * local.iter().sum::<f64>() / local.len() as f64)
            / sensitivity;
        if flux[i] <= threshold {
            continue;
        }
        if let Some(p) = peaks.last_mut()
            && i - *p < 6
        {
            if flux[i] > flux[*p] {
                *p = i;
            }
        } else {
            peaks.push(i);
        }
    }
    let first = (60. / max / DT).floor().max(2.) as usize;
    let last = ((60. / min / DT).ceil() as usize).min(len / 2);
    let mut winner = (0, 0.);
    // Sparse onset correlation also considers adjacent hops for off-grid tempos.
    let norm = peaks.iter().map(|&p| flux[p].powi(2)).sum::<f64>();
    for lag in first..=last {
        crate::system::check_canceled()?;
        let mut sum = 0.;
        for &p in &peaks {
            if p + lag >= len {
                break;
            }
            sum += flux[p]
                * (flux[p + lag]
                    + 0.4 * (flux[p + lag - 1] + flux.get(p + lag + 1).copied().unwrap_or(0.)));
        }
        let bpm = 60. / (lag as f64 * DT);
        let score = sum / (1. + prior * (bpm / prior_bpm).log2().abs());
        if score > winner.1 {
            winner = (lag, score);
        }
    }
    let mut period = 0.;
    let mut beats = vec![];
    let mut accents = vec![];
    if winner.1 > 0. && peaks.len() >= 3 {
        period = winner.0 as f64 * DT;
        let mut intervals = vec![];
        for pair in peaks.windows(2) {
            let t = (pair[1] - pair[0]) as f64 * DT;
            if (t - period).abs() < period * 0.1 {
                intervals.push(t);
            }
        }
        if !intervals.is_empty() {
            period = intervals.iter().sum::<f64>() / intervals.len() as f64;
        }
        period = period.clamp(60. / max, 60. / min);
        let mut phases = vec![0.; winner.0];
        for &p in &peaks {
            let k =
                ((p as f64 * DT / period).fract() * winner.0 as f64).round() as usize % winner.0;
            phases[k] += flux[p];
        }
        let phase = phases
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        let mut t = phase as f64 / winner.0 as f64 * period;
        if t > period * 0.85 {
            t -= period;
        }
        // Do not extrapolate a beat into silence beyond the observed onset span.
        let first_onset = peaks[0] as f64 * DT;
        let last_onset = *peaks.last().unwrap() as f64 * DT;
        t += ((first_onset - period * 0.16 - t) / period).ceil().max(0.) * period;
        while t < duration && t <= last_onset + period * 0.16 {
            let k = peaks.partition_point(|&p| (p as f64) * DT < t);
            let near = peaks[k.saturating_sub(1)..(k + 1).min(peaks.len())]
                .iter()
                .copied()
                .min_by(|a, b| ((*a as f64 * DT - t).abs()).total_cmp(&(*b as f64 * DT - t).abs()))
                .filter(|&p| (p as f64 * DT - t).abs() < period * 0.16);
            beats.push(near.map_or(t.max(0.), |p| p as f64 * DT));
            accents.push(near.map_or(0., |p| {
                energy[p.saturating_sub(1)..(p + 3).min(len)].iter().sum()
            }));
            t += period;
        }
    }
    let mut strength = vec![0.; bar];
    for (i, a) in accents.iter().enumerate() {
        strength[i % bar] += a;
    }
    let offset = (0..bar)
        .max_by(|&a, &b| {
            (strength[a] / beats.len().saturating_sub(a).div_ceil(bar).max(1) as f64).total_cmp(
                &(strength[b] / beats.len().saturating_sub(b).div_ceil(bar).max(1) as f64),
            )
        })
        .unwrap();
    let down = beats.iter().skip(offset).step_by(bar).copied().collect();
    let onsets = peaks.iter().map(|&p| p as f64 * DT).collect();
    let loud = peaks
        .iter()
        .map(|&p| {
            energy[p.saturating_sub(1)..(p + 3).min(len)]
                .iter()
                .sum::<f64>()
        })
        .collect::<Vec<_>>();
    let cutoff = loud.iter().copied().fold(0., f64::max) * peak_ratio;
    let impacts = peaks
        .iter()
        .zip(loud)
        .filter(|(_, e)| *e >= cutoff)
        .map(|(&p, _)| p as f64 * DT)
        .collect();
    // times to the ms, other measures to 3 significant digits
    let ms = |t: f64| J::Num((t * 1000.).round() / 1000.);
    let sig3 = |x: f64| {
        if x == 0. {
            return J::Num(0.);
        }
        let k = 10f64.powi(2 - x.abs().log10().floor() as i32);
        J::Num((x * k).round() / k)
    };
    // no tempo found: bpm, beat_period_s and confidence are null, not 0
    let (bpm, beat_period, confidence) = if period > 0. {
        (
            sig3(60. / period),
            ms(period),
            sig3((winner.1 / norm).clamp(0., 1.)),
        )
    } else {
        (J::Null, J::Null, J::Null)
    };
    let mut result = obj([
        ("duration_s", ms(duration)),
        ("sample_rate", num(RATE)),
        ("fps", J::Num(fps)),
        ("bpm", bpm),
        ("beat_period_s", beat_period),
        ("confidence", confidence),
    ]);
    for (name, ts) in [
        ("beats", beats),
        ("downbeats", down),
        ("onsets", onsets),
        ("energy_peaks", impacts),
    ] {
        result[format!("{name}_s").as_str()] = arr(ts.iter().map(|&t| ms(t)));
        result[format!("{name}_frames").as_str()] =
            arr(ts.iter().map(|t| num((t * fps).round() as usize)));
    }
    Ok(result)
}
pub fn execute(j: &J) -> R<J> {
    let duration = j["max_duration_s"].opt_f(600.)?;
    if duration <= 0. {
        return fail("max_duration_s must be positive");
    }
    let path = j["audio"].s()?;
    // one hop past the cap tells whether the file goes on
    let mut child = Command::new(crate::render_types::ffmpeg())
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(Path::new(path))
        .args([
            "-t",
            &(duration + DT).to_string(),
            "-vn",
            "-ac",
            "1",
            "-ar",
            "22050",
            "-f",
            "f32le",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .spawn()?;
    let mut capped = BufReader::new(child.stdout.take().unwrap())
        .take((duration * RATE as f64).round() as u64 * 4);
    let result = crate::system::encoder(&child).and_then(|_| {
        let r = analyze(&mut capped, j)?;
        let mut rest = capped.into_inner();
        let cut = rest.read(&mut [0u8; 4])? > 0;
        std::io::copy(&mut rest, &mut std::io::sink())?;
        Ok((r, cut))
    });
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    let (analysis, cut) = result?;
    if !status.success() {
        return fail("ffmpeg audio decode failed");
    }
    if cut {
        crate::system::adjusted(
            "audio",
            st(path),
            nums([0., analysis["duration_s"].f()?]),
            "cut_at_max_duration_s",
        );
    }
    Ok(analysis)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fft_and_synthetic_120bpm_click_track() -> R<()> {
        let mut a =
            std::array::from_fn(|i| ((std::f64::consts::TAU * 7. * i as f64 / N as f64).cos(), 0.));
        fft(&mut a);
        assert!((a[7].0 - 256.).abs() < 1e-8 && a[6].0.abs() < 1e-8);
        let mut pcm = vec![0u8; RATE * 8 * 4];
        for i in 0..16 {
            let start = i * RATE / 2 * 4;
            pcm[start..start + 4]
                .copy_from_slice(&(if i % 4 == 0 { 1f32 } else { 0.5 }).to_le_bytes());
        }
        let r = analyze(pcm.as_slice(), &obj([]))?;
        assert!((r["bpm"].f()? - 120.).abs() < 1.5);
        for (k, step, n) in [("beats_s", 0.5, 16), ("downbeats_s", 2., 4)] {
            assert_eq!(r[k].items()?.len(), n);
            for (i, t) in r[k].items()?.iter().enumerate() {
                assert!((t.f()? - i as f64 * step).abs() < 0.03);
            }
        }
        Ok(())
    }
}
