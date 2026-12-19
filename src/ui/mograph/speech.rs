//! Word timing from alignment files, or explicit pause-based estimates from local audio.
use crate::{R, fail, json::*, ui::layout};
use std::{
    io::{BufReader, Read},
    path::Path,
    process::{Command, Stdio},
};

const RATE: usize = 16000;
const WINDOW: usize = RATE / 100;
const HOP: f64 = WINDOW as f64 / RATE as f64;
const MIN_GAP: usize = 12;
// A timing row is copied into prepared UI and its graph, with start/end marks.
fn check_timings(count: usize) -> R<()> {
    let row = size_of::<Word>() + 3 * 7 * size_of::<J>() + 2 * (64 + size_of::<J>());
    if count > crate::system::mem_budget_bytes() / row {
        return fail("speech timings exceed the working memory budget");
    }
    Ok(())
}
type Word = (String, f64, f64);
type Span = [f64; 2];

fn aligned(text: &str) -> R<Vec<Word>> {
    let text = text.trim_start_matches('\u{feff}').trim();
    let mut words: Vec<Word> = vec![];
    if text.starts_with(['[', '{']) {
        let doc = parse(text.as_bytes())?;
        for (i, w) in doc.items()?.iter().enumerate() {
            super::check(w, "w t0 t1").map_err(|e| format!("row {i}: {e}"))?;
            words.push((
                w["w"]
                    .s()
                    .map_err(|e| format!("row {i}.w: {e}"))?
                    .trim()
                    .into(),
                w["t0"].f().map_err(|e| format!("row {i}.t0: {e}"))?,
                w["t1"].f().map_err(|e| format!("row {i}.t1: {e}"))?,
            ));
        }
    } else {
        for c in layout::cues(text)? {
            words.push((c.text.trim().into(), c.t0, c.t1))
        }
    }
    check_timings(words.len())?;
    if words.is_empty() {
        return fail("expected at least one word row");
    }
    let mut previous = 0.;
    for (i, (w, start, end)) in words.iter().enumerate() {
        if w.is_empty()
            || *start < previous
            || *end <= *start
            || !end.is_finite()
            || !start.is_finite()
        {
            return fail(&format!(
                "row {i}: need a nonempty word and ordered 0 <= t0 < t1 in seconds"
            ));
        }
        previous = *start;
    }
    Ok(words)
}

struct Energy {
    rms: Vec<f64>,
    bands: [Vec<f64>; 3],
    seconds: f64,
    threshold: f64,
    pauses: Vec<Span>,
    spans: Vec<Span>,
}
pub(crate) fn jaw_envelope(file: &str) -> R<Vec<f64>> {
    let data = Energy::decode(Path::new(file))?;
    let peak = data.rms.iter().copied().fold(0., f64::max);
    let mut y = 0.;
    let mut out = Vec::with_capacity(data.rms.len());
    for x in data.rms {
        let opening = if x > data.threshold {
            (x / peak).sqrt()
        } else {
            0.
        };
        y += (opening - y) * if opening > y { 0.65 } else { 0.32 };
        out.push(y);
    }
    Ok(out)
}
impl Energy {
    fn measure(mut stream: impl Read) -> R<Self> {
        let mut bytes = [0; WINDOW * 4];
        let mut count = 0;
        // Four energy channels, pause spans and copies in the prepared UI and graph.
        let max_windows = crate::system::mem_budget_bytes()
            / (4 * size_of::<f64>() + 2 * size_of::<Span>() + 3 * 4 * size_of::<J>());
        let mut rms = vec![];
        let mut bands: [Vec<f64>; 3] = Default::default();
        // Goertzel bins below 2 kHz. Parseval gives the remaining band including Nyquist.
        const LOW_BINS: usize = 20;
        let coeff: [f64; LOW_BINS] =
            std::array::from_fn(|k| 2. * (std::f64::consts::TAU * k as f64 / WINDOW as f64).cos());
        loop {
            crate::system::check_canceled()?;
            let mut n = 0;
            while n < bytes.len() {
                let got = stream.read(&mut bytes[n..])?;
                if got == 0 {
                    break;
                }
                n += got;
            }
            if n == 0 {
                break;
            }
            if !n.is_multiple_of(4) {
                return fail("incomplete PCM sample");
            }
            count += n / 4;
            if rms.len() >= max_windows {
                return fail("audio analysis exceeds the working memory budget");
            }
            let (mut prev, mut prev2) = ([0.; LOW_BINS], [0.; LOW_BINS]);
            let mut power = 0.;
            for &b in bytes[..n].as_chunks::<4>().0 {
                let x = f64::from(f32::from_le_bytes(b));
                power += x * x;
                for i in 0..LOW_BINS {
                    let v = x + coeff[i] * prev[i] - prev2[i];
                    prev2[i] = prev[i];
                    prev[i] = v;
                }
            }
            if !power.is_finite() {
                return fail("non-finite PCM sample");
            }
            rms.push((power / (n / 4) as f64).sqrt());
            let bin = |i: usize| {
                let (a, b) = (prev[i], prev2[i]);
                ((a * a + b * b - coeff[i] * a * b).max(0.) / WINDOW as f64)
                    * if i == 0 { 1. } else { 2. }
            };
            let bass = (0..3).map(bin).sum::<f64>().min(power);
            let mid = (3..LOW_BINS).map(bin).sum::<f64>().min(power - bass);
            for (dst, sum) in bands.iter_mut().zip([bass, mid, power - bass - mid]) {
                dst.push((sum / (n / 4) as f64).sqrt());
            }
        }
        if rms.is_empty() {
            return fail("decoded no audio samples");
        }
        let seconds = count as f64 / RATE as f64;
        let threshold = rms.iter().copied().fold(0., f64::max) * 0.03;
        let mut spans = vec![];
        let mut pauses = vec![];
        let mut i = 0;
        let mut start = 0.;
        while i < rms.len() {
            if rms[i] > threshold {
                i += 1;
                continue;
            }
            let first = i;
            while i < rms.len() && rms[i] <= threshold {
                i += 1
            }
            if i - first >= MIN_GAP || first == 0 || i == rms.len() {
                let a = first as f64 * HOP;
                let b = (i as f64 * HOP).min(seconds);
                if a > start {
                    spans.push([start, a])
                }
                pauses.push([a, b]);
                start = b;
            }
        }
        if start < seconds {
            spans.push([start, seconds])
        }
        Ok(Self {
            rms,
            bands,
            seconds,
            threshold,
            spans,
            pauses,
        })
    }
    fn decode(path: &Path) -> R<Self> {
        if !path.is_file() {
            return fail(&format!("{}: expected a local audio file", path.display()));
        }
        let mut child = Command::new(crate::media::ffmpeg())
            .args([
                "-nostdin",
                "-v",
                "error",
                "-protocol_whitelist",
                "file",
                "-i",
            ])
            .arg(path)
            .args([
                "-vn",
                "-ac",
                "1",
                "-ar",
                &RATE.to_string(),
                "-f",
                "f32le",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(crate::media::launch_error)?;
        let result = crate::system::encoder(&child)
            .and_then(|_| Self::measure(BufReader::new(child.stdout.take().unwrap())));
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait()?;
        let energy = result?;
        if !status.success() {
            return crate::fail_hint("ffmpeg audio decode failed", crate::media::FF_HINT);
        }
        Ok(energy)
    }
    fn report(self, phrases: usize) -> J {
        let [bass, mid, treble] = self.bands;
        obj([
            ("hop_s", J::Num(HOP)),
            ("duration_s", J::Num(self.seconds)),
            (
                "peak_rms",
                J::Num(self.rms.iter().copied().fold(0., f64::max)),
            ),
            ("threshold_rms", J::Num(self.threshold)),
            ("pause_min_s", J::Num(MIN_GAP as f64 * HOP)),
            ("pauses", arr(self.pauses.into_iter().map(nums))),
            ("speech_spans", num(self.spans.len())),
            ("phrases", num(phrases)),
            (
                "bands_hz",
                arr([[0., 250.], [250., 2000.], [2000., 8000.]].map(nums)),
            ),
            ("bass", nums(bass)),
            ("mid", nums(mid)),
            ("treble", nums(treble)),
            ("rms", nums(self.rms)),
        ])
    }
}

// When the punctuation and pause counts disagree, use cumulative sound duration.
// Both ends of a gap have the same sound-time; an onset at that time belongs after the gap.
fn distribute(words: &[(&str, usize)], spans: &[Span], out: &mut Vec<Word>) {
    let total = words.iter().map(|(_, n)| n).sum::<usize>() as f64;
    let seconds = spans.iter().map(|[a, b]| b - a).sum::<f64>();
    let mut i = 0;
    let mut base = 0.;
    let mut time = |u: f64, onset: bool| {
        while i + 1 < spans.len() {
            let next = base + (spans[i][1] - spans[i][0]);
            if u < next - 1e-10 || !onset && u <= next + 1e-10 {
                break;
            }
            base = next;
            i += 1;
        }
        let [a, b] = spans[i];
        (a + (u - base)).clamp(a, b)
    };
    let mut units = 0;
    for &(w, n) in words {
        let t0 = time(seconds * units as f64 / total, true);
        units += n;
        let t1 = time(seconds * units as f64 / total, false);
        out.push((w.into(), t0, t1));
    }
}

fn estimate(text: &str, spans: &[Span]) -> R<(Vec<Word>, usize)> {
    if spans.is_empty() {
        return fail("no non-silent windows for speech estimation");
    }
    let mut words = vec![];
    let mut ends = vec![];
    for token in text.split_whitespace() {
        let w = token.trim_matches([
            '.', ',', '!', '?', ';', ':', '…', '。', '、', '！', '？', '，', '“', '”', '"',
        ]);
        if !w.is_empty() {
            check_timings(words.len() + 1)?;
            let chars: Vec<_> = w.chars().collect();
            words.push((w, layout::clusters(&chars, 0, chars.len()).len()));
        }
        if token.trim_end_matches(['"', '”']).ends_with([
            '.', ',', '!', '?', ';', ':', '…', '。', '、', '！', '？', '，',
        ]) && ends.last().copied().unwrap_or(0) < words.len()
        {
            ends.push(words.len());
        }
    }
    if words.is_empty() {
        return fail("expected at least one word");
    }
    if ends.last() != Some(&words.len()) {
        ends.push(words.len())
    }
    let mut out = vec![];
    if ends.len() == spans.len() {
        let mut start = 0;
        for (&end, span) in ends.iter().zip(spans) {
            distribute(&words[start..end], std::slice::from_ref(span), &mut out);
            start = end;
        }
    } else {
        distribute(&words, spans, &mut out)
    }
    Ok((out, ends.len()))
}

fn timing_file(j: &J, key: &str) -> R<Vec<Word>> {
    let path = j[key].s()?;
    let bytes = crate::buffers::read_file(Path::new(path), 4 << 20)
        .map_err(|e| format!("ui.speech.{key}: {e}"))?;
    let s = std::str::from_utf8(&bytes).map_err(|e| format!("ui.speech.{key}: {e}"))?;
    aligned(s).map_err(|e| format!("ui.speech.{key}: {path}: {e}").into())
}

fn syllables(words: &[Word], aligned: Option<&[Word]>) -> R<J> {
    let mut rows = Vec::new();
    if let Some(entries) = aligned {
        check_timings(words.len() + entries.len())?;
        for (k, (s, a, b)) in entries.iter().enumerate() {
            let i = words.partition_point(|w| w.1 <= *a);
            let word = if i > 0 && *b <= words[i - 1].2 {
                num(i)
            } else {
                J::Null
            };
            rows.push(arr([
                num(k + 1),
                word,
                st(s),
                J::Num(*a),
                J::Num(*b),
                st("file"),
            ]));
        }
    } else {
        if words.is_empty() {
            return fail("ui.speech.syllables needs word times or a transcript");
        }
        for (i, (word, a, b)) in words.iter().enumerate() {
            let chars: Vec<_> = word.chars().collect();
            let starts = layout::clusters(&chars, 0, chars.len());
            let parts: Vec<String> = starts
                .iter()
                .enumerate()
                .filter(|&(_, &s)| !chars[s].is_whitespace() && !chars[s].is_ascii_punctuation())
                .map(|(k, &s)| {
                    chars[s..starts.get(k + 1).copied().unwrap_or(chars.len())]
                        .iter()
                        .collect()
                })
                .collect();
            check_timings(words.len() + rows.len() + parts.len())?;
            let at = |k: usize| {
                if k == parts.len() {
                    *b
                } else {
                    a + (b - a) * (k as f64 / parts.len() as f64)
                }
            };
            for (k, s) in parts.iter().enumerate() {
                let (t0, t1) = (at(k), at(k + 1));
                if t0 >= t1 {
                    return fail(
                        "ui.speech.syllables: word span too small for distinct cluster times",
                    );
                }
                rows.push(arr([
                    num(rows.len() + 1),
                    num(i + 1),
                    st(s),
                    J::Num(t0),
                    J::Num(t1),
                    st("cluster_estimated"),
                ]));
            }
        }
        if rows.is_empty() {
            return fail("ui.speech.syllables: no spoken clusters");
        }
        crate::system::adjusted(
            "ui.speech.syllables",
            J::Bool(true),
            st("cluster_split"),
            "syllables_estimated",
        );
    }
    Ok(arr(rows))
}

pub(super) fn read(j: &J) -> R<(Vec<Word>, &'static str, J)> {
    super::check(j, "words_file audio text keywords syllables syllables_file")
        .map_err(|e| format!("ui.speech: {e}"))?;
    let exact = j["syllables_file"] != J::Null;
    if exact && j["syllables"] != J::Null {
        return fail("ui.speech: give syllables or syllables_file, not both");
    }
    let energy = if j["audio"] != J::Null {
        Some(
            Energy::decode(Path::new(j["audio"].s()?))
                .map_err(|e| format!("ui.speech.audio: {e}"))?,
        )
    } else {
        None
    };
    let mut phrases = 0;
    let (words, source) = if j["words_file"] != J::Null {
        (timing_file(j, "words_file")?, "file")
    } else if exact && j["text"] == J::Null {
        (vec![], "file")
    } else {
        let e = energy
            .as_ref()
            .ok_or("ui.speech: give words_file or audio")?;
        if j["text"] == J::Null {
            (vec![], "audio")
        } else {
            let (words, n) =
                estimate(j["text"].s()?, &e.spans).map_err(|e| format!("ui.speech.text: {e}"))?;
            phrases = n;
            crate::system::adjusted("ui.speech", J::Null, st("pause_split"), "speech_estimated");
            (words, "estimated")
        }
    };
    let mut facts = energy.map_or_else(|| obj([]), |e| e.report(phrases));
    if exact {
        facts["syllables"] = syllables(&words, Some(&timing_file(j, "syllables_file")?))?;
    } else if super::boolean(&j["syllables"])? {
        facts["syllables"] = syllables(&words, None)?;
    }
    Ok((words, source, facts))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timings_can_exceed_old_word_and_cluster_limits() -> R<()> {
        let (words, _) = estimate(&"x ".repeat(8193), &[[0., 100.]])?;
        assert_eq!(words.len(), 8193);
        assert_eq!(syllables(&words, None)?.items()?.len(), 8193);
        Ok(())
    }
    #[test]
    fn bands_and_cluster_timing_have_known_reference_values() -> R<()> {
        let mut pcm = vec![];
        for bin in [1., 10., 40.] {
            for i in 0..WINDOW {
                let x = (std::f64::consts::TAU * bin * i as f64 / WINDOW as f64).sin();
                pcm.extend((x as f32).to_le_bytes());
            }
        }
        let e = Energy::measure(pcm.as_slice())?;
        for i in 0..3 {
            assert!((e.bands[i][i] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6);
            assert!(
                (e.rms[i].powi(2) - e.bands.iter().map(|b| b[i].powi(2)).sum::<f64>()).abs()
                    < 1e-10
            );
        }
        let words = [("래치.".into(), 0., 1.)];
        let estimated = syllables(&words, None)?;
        assert_eq!(estimated.items()?.len(), 2);
        assert_eq!(
            estimated.items()?[1],
            arr([
                num(2),
                num(1),
                st("치"),
                J::Num(0.5),
                num(1),
                st("cluster_estimated")
            ])
        );
        let file = syllables(&words, Some(&[("치".into(), 0.67, 0.96)]))?;
        assert_eq!(
            file.items()?[0],
            arr([
                num(1),
                num(1),
                st("치"),
                J::Num(0.67),
                J::Num(0.96),
                st("file")
            ])
        );
        Ok(())
    }
    #[test]
    fn aligned_and_estimated_words_keep_distinct_time_sources() -> R<()> {
        let expected = vec![("래치".to_string(), 0.35, 0.65)];
        for s in [
            "[{\"w\":\"래치\",\"t0\":0.35,\"t1\":0.65}]",
            "1\n00:00:00,350 --> 00:00:00,650\n래치",
            "WEBVTT\n\n00:00.350 --> 00:00.650\n<v A>래치",
        ] {
            assert_eq!(aligned(s)?, expected)
        }
        assert!(aligned("1\n00:02.100 --> 00:01.000\nx").is_err());
        let mut pcm = vec![];
        for (windows, sample) in [(5, 0f32), (30, 0.5), (20, 0.), (25, 0.25), (3, 0.)] {
            pcm.extend(sample.to_le_bytes().repeat(windows * WINDOW));
        }
        let energy = Energy::measure(pcm.as_slice())?;
        assert_eq!(energy.rms[5], 0.5);
        assert_eq!(energy.pauses.len(), 3);
        let (words, phrases) = estimate("한 두번, 끝.", &energy.spans)?;
        assert_eq!(phrases, 2);
        assert!((words[0].1 - 0.05).abs() < 1e-8);
        assert!((words[0].2 - 0.15).abs() < 1e-8);
        assert!((words[1].2 - 0.35).abs() < 1e-8);
        assert_eq!(words[2].0, "끝");
        assert!((words[2].1 - 0.55).abs() < 1e-8);
        let (fallback, n) = estimate("한두세 네다", &energy.spans)?;
        assert_eq!(n, 1);
        assert!((fallback[0].2 - 0.58).abs() < 1e-8);
        assert!(estimate("abc", &[]).is_err());
        assert!(Energy::measure(f32::NAN.to_le_bytes().as_slice()).is_err());
        assert!(Energy::measure(&[0u8][..]).is_err());
        Ok(())
    }
}
