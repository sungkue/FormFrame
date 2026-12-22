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

fn spectrum(pcm: &[u8]) -> R<(Vec<f64>, Vec<f64>)> {
    let window: [f64; N] =
        std::array::from_fn(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / N as f64).cos());
    let mut samples = [0.; N];
    let mut previous = [0.; 6];
    let (mut flux, mut energy) = (Vec::new(), Vec::new());
    for bytes in pcm.chunks(HOP * 4) {
        crate::system::check_canceled()?;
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
    Ok((flux, energy))
}

// Each flux value depends on two overlapping FFTs. Include the two preceding
// hops in the content key so an edit invalidates the correct boundary.
fn features(mut reader: impl Read, limit: usize) -> R<(Vec<f64>, Vec<f64>, f64)> {
    static CACHE: crate::bake_cache::BakeCache<String, (Vec<f64>, Vec<f64>)> =
        crate::bake_cache::BakeCache::new();
    const PREFIX: usize = N * 4;
    let mut buffer = vec![0u8; PREFIX + HOP * 4 * 256];
    let (mut flux, mut energy) = (Vec::new(), Vec::new());
    let mut count = 0usize;
    // Two feature tracks, peak/tempo work vectors and up to eight JSON output tracks.
    let bytes_per_hop = 12 * size_of::<f64>() + 8 * size_of::<J>();
    let max_hops = crate::system::mem_budget_bytes() / bytes_per_hop;
    loop {
        crate::system::check_canceled()?;
        let bytes = &mut buffer[PREFIX..];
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
        count = count.saturating_add(n / 4);
        if count.div_ceil(HOP) > max_hops {
            return fail(
                "beat-detect exceeds working memory, set max_duration_s or increase --mem-mb",
            );
        }
        let pcm = &buffer[..PREFIX + n];
        let key = if limit == 0 {
            String::new()
        } else {
            crate::batch::sha256::stream_digest(pcm, pcm.len() as u64)?
        };
        let (data, hit) = CACHE.get_or_bake(
            key,
            limit,
            || spectrum(pcm),
            |k, d| k.capacity() + (d.0.capacity() + d.1.capacity()) * size_of::<f64>(),
        )?;
        crate::system::cache_event(if hit { "beat_fft_hit" } else { "beat_fft_miss" });
        flux.extend_from_slice(&data.0[2..]);
        energy.extend_from_slice(&data.1[2..]);
        buffer.copy_within(n..n + PREFIX, 0);
    }
    Ok((flux, energy, count as f64 / RATE as f64))
}

fn analyze(reader: impl Read, j: &J) -> R<J> {
    let fps = j["fps"].opt_f(30.)?;
    if !fps.is_finite() || fps < 1. {
        return fail("fps must be at least 1");
    }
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
    if bar < 2 {
        return fail("beats_per_bar must be at least 2");
    }
    let (flux, energy, duration) = features(reader, crate::system::cache_budget().shared)?;
    if duration * fps > u32::MAX as f64 {
        return fail("beat-detect frame number exceeds the supported integer range");
    }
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
    // Half the flux-weighted mean flux: beats reach it, noise between them does not.
    let strong = 0.5 * norm / peaks.iter().map(|&p| flux[p]).sum::<f64>();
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
        // The period is an estimate, so its error would smear a phase taken over the whole file.
        let nominal = period;
        let lead = peaks.iter().position(|&p| flux[p] >= strong).unwrap_or(0);
        let mut phases = vec![0.; winner.0];
        for &p in peaks[lead..]
            .iter()
            .take_while(|&&p| ((p - peaks[lead]) as f64) * DT < 16. * nominal)
        {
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
            // Follow the music in phase and tempo: a fixed step leaves it within a minute.
            // Weak onsets pull less, so noise in a break does not lead the clock away.
            if let Some(p) = near {
                let error = (p as f64 * DT - t) * (flux[p] / strong).min(1.);
                t += 0.5 * error;
                period = (period + 0.05 * error).clamp(nominal * 0.95, nominal * 1.05);
            }
            t += period;
        }
        // Report the tempo of the beats, not the estimate they started from.
        period = match beats[..] {
            [first, .., end] => (end - first) / (beats.len() - 1) as f64,
            _ => nominal,
        }
        .clamp(60. / max, 60. / min);
    }
    // Empty beat phases need no storage, even when the requested bar outlasts the clip.
    let mut strength = vec![0.; bar.min(beats.len().max(1))];
    for (i, a) in accents.iter().enumerate() {
        strength[i % bar] += a;
    }
    let offset = (0..strength.len())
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
    let duration = j["max_duration_s"].opt_f(0.)?;
    if !duration.is_finite() || duration < 0. {
        return fail("max_duration_s must be nonnegative");
    }
    let path = j["audio"].s()?;
    let mut command = Command::new(crate::media::ffmpeg());
    command
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(Path::new(path));
    let mut bytes = u64::MAX;
    if duration > 0. {
        // Decode one extra hop so a real cut still appears in adjusted.
        bytes = ((duration * RATE as f64).round() as u64).saturating_mul(4);
        command.arg("-t").arg((duration + DT).to_string());
    }
    let mut child = command
        .args(["-vn", "-ac", "1", "-ar", "22050", "-f", "f32le", "pipe:1"])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(crate::media::launch_error)?;
    let mut capped = BufReader::new(child.stdout.take().unwrap()).take(bytes);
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
        return crate::fail_hint("ffmpeg audio decode failed", crate::media::FF_HINT);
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
        // Changing the final sample before a chunk boundary also changes
        // the first spectrum after it. Compare against an unsplit FFT pass.
        for sample in [0.0f32, 0.25] {
            let at = HOP * 4 * 256 - 4;
            pcm[at..at + 4].copy_from_slice(&sample.to_le_bytes());
            let (flux, energy, _) = features(pcm.as_slice(), 1 << 20)?;
            assert_eq!((flux, energy), spectrum(&pcm)?);
        }
        pcm[HOP * 4 * 256 - 4..HOP * 4 * 256].fill(0);
        let high = analyze(
            pcm.as_slice(),
            &obj([("fps", num(480)), ("beats_per_bar", num(16))]),
        )?;
        assert_eq!(high["fps"].u()?, 480);
        assert_eq!(high["downbeats_s"].items()?.len(), 1);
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

    /// Decaying tones at `times` over quiet noise, every fourth one louder and lower.
    fn track(times: &[f64], seconds: usize) -> Vec<u8> {
        let mut seed = 1u32;
        let mut x: Vec<f32> = (0..RATE * seconds)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed as f64 / u32::MAX as f64 - 0.5) as f32 * 0.01
            })
            .collect();
        for (k, t) in times.iter().enumerate() {
            let (amp, hz) = if k % 4 == 0 {
                (0.8, 200.)
            } else {
                (0.5, 1800.)
            };
            let at = (t * RATE as f64) as usize;
            for (i, y) in x[at..].iter_mut().take(800).enumerate() {
                let i = i as f64;
                let w = std::f64::consts::TAU * hz / RATE as f64;
                *y += (amp * (-i / 200.).exp() * (w * i).sin()) as f32;
            }
        }
        x.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn grid(bpm: f64, seconds: usize) -> Vec<f64> {
        (0..)
            .map(|k| 0.3 + k as f64 * 60. / bpm)
            .take_while(|&t| t < seconds as f64 - 0.2)
            .collect()
    }

    /// Beats up to the last click, how many of them are over 30 ms from every click, and the bpm.
    fn off_beats(sounded: &[f64], clicks: &[f64], seconds: usize) -> R<(usize, usize, f64)> {
        let r = analyze(track(sounded, seconds).as_slice(), &obj([]))?;
        let end = clicks.last().unwrap() + 0.03;
        let mut beats = vec![];
        for t in r["beats_s"].items()? {
            beats.push(t.f()?);
        }
        beats.retain(|&t| t <= end);
        let off = beats
            .iter()
            .filter(|&&t| clicks.iter().all(|c| (c - t).abs() > 0.03))
            .count();
        Ok((beats.len(), off, r["bpm"].f()?))
    }

    #[test]
    fn beats_stay_on_a_three_minute_track() -> R<()> {
        // 128 BPM is reported at half tempo, so its beats land on every second click.
        for (bpm, reported) in [
            (72., 72.),
            (92., 92.),
            (107., 107.),
            (128., 64.),
            (137., 137.),
        ] {
            let clicks = grid(bpm, 180);
            let (n, off, got) = off_beats(&clicks, &clicks, 180)?;
            assert!(
                n.abs_diff((clicks.len() as f64 * reported / bpm) as usize) <= 2,
                "{bpm}: {n} beats"
            );
            assert!(off * 100 <= n, "{bpm}: {off} of {n} beats off the clicks");
            assert!((got - reported).abs() <= 0.6, "{bpm}: reported {got}");
        }
        Ok(())
    }

    #[test]
    fn beats_find_the_music_again_after_a_break() -> R<()> {
        // The last 16 beats of every 64 are silent. The beats after a break must be on the clicks.
        let clicks = grid(107., 180);
        let sounded: Vec<f64> = clicks
            .iter()
            .enumerate()
            .filter(|(k, _)| k / 16 % 4 != 3)
            .map(|(_, t)| *t)
            .collect();
        let r = analyze(track(&sounded, 180).as_slice(), &obj([]))?;
        for t in r["beats_s"].items()? {
            let t = t.f()?;
            let near = |c: &[f64]| c.iter().map(|c| (c - t).abs()).fold(f64::MAX, f64::min);
            // 0.28 s is half a beat: next to a sounded click, so not inside a break
            let music = sounded[0]..*sounded.last().unwrap();
            if music.contains(&t) && near(&sounded) < 0.28 {
                assert!(near(&sounded) < 0.03, "beat at {t} is off the clicks");
            }
        }
        Ok(())
    }
}
