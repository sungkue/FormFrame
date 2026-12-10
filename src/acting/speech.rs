//! Speech without audio (w3g 2.3): spoken units, pauses, word beats and the jaw envelope of a line.
//! Times are seconds from the line start.

use crate::{body::Body, model::Model};

/// Beat rise and decay (s) at each word start.
const BEAT_RISE_S: f64 = 0.12;
const BEAT_DECAY_S: f64 = 0.25;
/// Pause (s) after `, ，、` and after `. ! ? 。！？…`, before `pause_s` scaling.
const COMMA_PAUSE_S: f64 = 0.25;
const STOP_PAUSE_S: f64 = 0.45;

#[derive(Clone, Copy)]
enum Class {
    Hangul,
    Kana,
    Ideograph,
    /// Vowel groups of an alphabetic run (min 1 per run), and digits.
    Alpha,
}

/// Units per second at effort 0 (published conversational rates).
fn base_rate(c: Class) -> f64 {
    match c {
        Class::Hangul => 6.0,
        Class::Kana => 7.5,
        Class::Ideograph => 5.0,
        Class::Alpha => 4.5,
    }
}

enum Char {
    /// One unit of a syllabic script.
    Unit(Class),
    /// A small kana: part of the previous mora.
    Silent,
    Letter {
        vowel: bool,
    },
    Pause(f64),
    Space,
    Other,
}

fn classify(c: char) -> Char {
    const SMALL_KANA: &str = "ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮ";
    match c as u32 {
        0xAC00..=0xD7A3 => Char::Unit(Class::Hangul),
        _ if SMALL_KANA.contains(c) => Char::Silent,
        0x3041..=0x3096 | 0x30A1..=0x30FA | 0x30FC => Char::Unit(Class::Kana),
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FFFF => {
            Char::Unit(Class::Ideograph)
        }
        _ if c.is_ascii_digit() => Char::Unit(Class::Alpha),
        _ if matches!(c, ',' | '，' | '、') => Char::Pause(COMMA_PAUSE_S),
        _ if matches!(c, '.' | '!' | '?' | '。' | '！' | '？' | '…') => {
            Char::Pause(STOP_PAUSE_S)
        }
        _ if c.is_whitespace() => Char::Space,
        _ if c.is_alphabetic() => Char::Letter {
            vowel: c.to_lowercase().next().is_some_and(|l| {
                "aeiouyàáâãäåæèéêëìíîïòóôõöøùúûüýÿœāăąēĕėęěīĭįıōŏőūŭůűųаеёиоуыэюяαεηιουωάέήίόύώ"
                    .contains(l)
            }),
        },
        _ => Char::Other,
    }
}

/// Line under construction: time so far, pause owed to the next unit, word and phrase state.
struct Reader {
    line: Line,
    rate_sps: Option<f64>,
    /// 1 − 0.2·effort
    slow: f64,
    t: f64,
    pending: f64,
    word_open: bool,
    phrase_first: bool,
}

impl Reader {
    fn emit(&mut self, class: Class) {
        self.t += std::mem::take(&mut self.pending);
        if !self.word_open {
            let amp = if self.phrase_first { 1. } else { 0.6 };
            self.line.words.push((self.t, amp));
            self.word_open = true;
            self.phrase_first = false;
        }
        let d = 1. / (self.rate_sps.unwrap_or(base_rate(class)) * self.slow);
        self.line.units.push([self.t, self.t + d]);
        self.t += d;
    }
}

/// Timing of one spoken line.
pub struct Line {
    /// [start, end] of every spoken unit (syllable, mora, ideograph, vowel group, digit).
    pub units: Vec<[f64; 2]>,
    /// Word start and beat amplitude: 1 phrase-first, 0.6 other, ×1.5 before `!`.
    pub words: Vec<(f64, f64)>,
    pub dur: f64,
}

impl Line {
    /// Units: Hangul block 1, kana 1 mora (small kana 0), CJK ideograph 1, digit 1, other alphabetic
    /// runs (whitespace, punctuation and digits end a run; apostrophes do not) 1 per vowel group,
    /// min 1. Unit time 1/(rate·(1 − 0.2·effort)), rate = `rate_sps` or the class rate. A pause
    /// (comma 0.25 s, stop 0.45 s, × `pause_scale`, one per punctuation run) is spent only before a
    /// following unit. `dur_s` rescales every time to that length.
    pub fn new(
        text: &str,
        effort: f64,
        rate_sps: Option<f64>,
        pause_scale: f64,
        dur_s: Option<f64>,
    ) -> Line {
        let mut r = Reader {
            line: Line {
                units: Vec::new(),
                words: Vec::new(),
                dur: 0.,
            },
            rate_sps,
            slow: 1. - 0.2 * effort,
            t: 0.,
            pending: 0.,
            word_open: false,
            phrase_first: true,
        };
        let mut boosted: Option<usize> = None;
        // alphabetic run: open, units so far, previous letter was a vowel
        let (mut run, mut run_units, mut prev_vowel) = (false, 0, false);
        for c in text.chars().chain(std::iter::once(' ')) {
            let class = classify(c);
            if run && !matches!(class, Char::Letter { .. }) && !matches!(c, '\'' | '’') {
                if run_units == 0 {
                    r.emit(Class::Alpha);
                }
                run = false;
            }
            match class {
                Char::Unit(k) => r.emit(k),
                Char::Letter { vowel } => {
                    if !run {
                        (run, run_units, prev_vowel) = (true, 0, false);
                    }
                    if vowel && !prev_vowel {
                        run_units += 1;
                        r.emit(Class::Alpha);
                    }
                    prev_vowel = vowel;
                }
                Char::Pause(p) => {
                    r.pending = r.pending.max(p * pause_scale);
                    r.word_open = false;
                    r.phrase_first = true;
                    let last = r.line.words.len().checked_sub(1);
                    if let Some(i) = last.filter(|_| matches!(c, '!' | '！')) {
                        if boosted != Some(i) {
                            r.line.words[i].1 *= 1.5;
                            boosted = Some(i);
                        }
                    }
                }
                Char::Space => r.word_open = false,
                Char::Silent | Char::Other => {}
            }
        }
        let Reader { mut line, t, .. } = r;
        line.dur = t;
        if let Some(d) = dur_s {
            let k = if t > 0. { d / t } else { 0. };
            for u in &mut line.units {
                *u = [u[0] * k, u[1] * k];
            }
            for w in &mut line.words {
                w.0 *= k;
            }
            line.dur = d;
        }
        line
    }

    /// Units per second of speaking time (pauses excluded); 0 without units.
    pub fn rate(&self) -> f64 {
        let speaking: f64 = self.units.iter().map(|u| u[1] - u[0]).sum();
        if speaking > 0. {
            self.units.len() as f64 / speaking
        } else {
            0.
        }
    }

    /// Jaw opening 0..1: |sin(π·unit phase)| inside a unit, 0 in pauses.
    pub fn jaw(&self, t: f64) -> f64 {
        let i = self.units.partition_point(|u| u[0] <= t);
        match i.checked_sub(1).map(|i| self.units[i]) {
            Some([a, b]) if t < b => (std::f64::consts::PI * (t - a) / (b - a)).sin().abs(),
            _ => 0.,
        }
    }

    /// Sum of word beats at `t`: amplitude × smoothstep rise over 0.12 s from the word start, then a
    /// smoothstep decay over 0.25 s.
    pub fn beat(&self, t: f64) -> f64 {
        let first = self
            .words
            .partition_point(|w| w.0 <= t - BEAT_RISE_S - BEAT_DECAY_S);
        let last = self.words.partition_point(|w| w.0 <= t);
        self.words[first..last]
            .iter()
            .map(|&(start, amp)| {
                let u = t - start;
                amp * if u < BEAT_RISE_S {
                    crate::timeline::smoothstep(u / BEAT_RISE_S)
                } else {
                    1. - crate::timeline::smoothstep((u - BEAT_RISE_S) / BEAT_DECAY_S)
                }
            })
            .sum()
    }

    /// Time of the largest beat maximum (first on ties); 0 without words.
    pub fn peak(&self) -> f64 {
        self.words
            .iter()
            .fold(None, |best: Option<(f64, f64)>, &w| match best {
                Some(b) if b.1 >= w.1 => Some(b),
                _ => Some(w),
            })
            .map_or(0., |w| w.0 + BEAT_RISE_S)
    }
}

/// What opens the mouth: the body's jaw role, else a morph target named /jaw|mouth.?open|^aa$/i.
pub enum Jaw {
    Bone(usize),
    /// Mesh node and morph target index.
    Morph(usize, usize),
    Missing,
}

impl Jaw {
    pub fn name(&self) -> &'static str {
        match self {
            Jaw::Bone(_) => "bone",
            Jaw::Morph(..) => "morph",
            Jaw::Missing => "none",
        }
    }
}

fn jaw_morph_name(name: &str) -> bool {
    let n = name.to_lowercase();
    let mouth_open = n.match_indices("mouth").any(|(i, _)| {
        let rest = &n[i + 5..];
        rest.starts_with("open")
            || rest
                .chars()
                .next()
                .is_some_and(|c| rest[c.len_utf8()..].starts_with("open"))
    });
    n.contains("jaw") || mouth_open || n == "aa"
}

pub fn jaw_source(m: &Model, body: &Body) -> Jaw {
    if let Some(b) = body.jaw {
        return Jaw::Bone(b);
    }
    let nodes = m.doc["nodes"].list().unwrap_or(&[]);
    let meshes = m.doc["meshes"].list().unwrap_or(&[]);
    for mesh in m.meshes.iter().filter(|x| !x.targets.is_empty()) {
        let Some(gltf_mesh) = nodes
            .get(mesh.node)
            .and_then(|n| n["mesh"].u().ok())
            .and_then(|i| meshes.get(i))
        else {
            continue;
        };
        let names = gltf_mesh["extras"]["targetNames"].list().unwrap_or(&[]);
        if let Some(k) = names.iter().position(|n| n.s().is_ok_and(jaw_morph_name)) {
            return Jaw::Morph(mesh.node, k);
        }
    }
    Jaw::Missing
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dur(text: &str) -> f64 {
        Line::new(text, 0., None, 1., None).dur
    }

    #[test]
    fn hangul_syllables_and_pauses() {
        assert!((dur("가나다라마바사아자차") - 10. / 6.).abs() < 1e-12);
        let l = Line::new("가나다라마바사아자차", 0., Some(5.), 1., None);
        assert!((l.dur - 2.).abs() < 1e-12);
        // comma pause inside, no pause after the last unit
        assert!((dur("가나, 다라.") - (4. / 6. + 0.25)).abs() < 1e-12);
        // eojeol = word
        assert_eq!(
            Line::new("왜 여기까지 왔느냐", 0., None, 1., None)
                .words
                .len(),
            3
        );
    }

    #[test]
    fn latin_vowel_groups() {
        assert!((dur("hello world") - 3. / 4.5).abs() < 1e-12);
        assert_eq!(Line::new("don't", 0., None, 1., None).units.len(), 1);
        assert_eq!(Line::new("psst hmm", 0., None, 1., None).units.len(), 2);
        assert_eq!(Line::new("café queue", 0., None, 1., None).units.len(), 3);
    }

    #[test]
    fn kana_ideographs_digits_and_other_scripts() {
        // き ょ う (small ょ silent) = 2 morae; ー counts
        assert_eq!(Line::new("きょう", 0., None, 1., None).units.len(), 2);
        assert_eq!(Line::new("キャー", 0., None, 1., None).units.len(), 2);
        assert!((dur("你好世界") - 4. / 5.).abs() < 1e-12);
        assert_eq!(Line::new("2026", 0., None, 1., None).units.len(), 4);
        // Cyrillic vowels, Thai and jamo runs get at least one unit per run
        assert_eq!(Line::new("привет", 0., None, 1., None).units.len(), 2);
        assert_eq!(Line::new("ㅋㅋㅋ สวัสดี", 0., None, 1., None).units.len(), 2);
    }

    #[test]
    fn punctuation_runs_and_empty_lines() {
        assert!((dur("가... 나") - (2. / 6. + 0.45)).abs() < 1e-12);
        assert!((dur("가?! 나") - (2. / 6. + 0.45)).abs() < 1e-12);
        assert_eq!(dur(""), 0.);
        assert_eq!(dur("...!"), 0.);
        let l = Line::new("", 0., None, 1., Some(1.5));
        assert_eq!((l.dur, l.units.len()), (1.5, 0));
        assert_eq!(l.peak(), 0.);
    }

    #[test]
    fn effort_pause_scale_and_dur_override() {
        assert!((Line::new("가나", 0.5, None, 1., None).dur - 2. / (6. * 0.9)).abs() < 1e-12);
        assert!((Line::new("가, 나", 0., None, 2., None).dur - (2. / 6. + 0.5)).abs() < 1e-12);
        let natural = 2. / 6. + 0.25;
        let l = Line::new("가, 나", 0., None, 1., Some(2. * natural));
        assert!((l.units[1][0] - 2. * (1. / 6. + 0.25)).abs() < 1e-12);
        assert!((l.dur - 2. * natural).abs() < 1e-12);
    }

    #[test]
    fn beats_word_starts_and_peak() {
        let l = Line::new("Go back now! Fine.", 0., None, 1., None);
        let amps: Vec<f64> = l.words.iter().map(|w| w.1).collect();
        assert_eq!(amps, vec![1., 0.6, 0.6 * 1.5, 1.]);
        // "Go" is the first word with the largest amplitude
        assert!((l.peak() - BEAT_RISE_S).abs() < 1e-12);
        assert!((l.beat(BEAT_RISE_S) - 1.).abs() < 1e-12);
        assert_eq!(l.beat(-0.01), 0.);
        // the pause before "Fine" separates words by 0.45 s more than the units alone
        assert!((l.words[3].0 - (3. / 4.5 + 0.45)).abs() < 1e-12);
    }

    #[test]
    fn jaw_opens_inside_units_and_closes_in_pauses() {
        let l = Line::new("가, 나", 0., None, 1., None);
        let u = l.units[0];
        assert!((l.jaw(0.5 * (u[0] + u[1])) - 1.).abs() < 1e-12);
        assert_eq!(l.jaw(u[1] + 0.1), 0.);
        assert_eq!(l.jaw(-1.), 0.);
    }

    #[test]
    fn jaw_morph_names() {
        for n in ["jawOpen", "Mouth_Open", "mouthopen", "AA", "mouth open"] {
            assert!(jaw_morph_name(n), "{n}");
        }
        for n in ["blink", "mouthSmile", "aah"] {
            assert!(!jaw_morph_name(n), "{n}");
        }
    }
}
