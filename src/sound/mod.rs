//! `sound`: procedural audio on the shot timeline. Layers of synthesised parts are placed against
//! the camera of the shot results (`bind`), mixed through sends, reverbs and a limiter, measured
//! (`meter`) and written as a 16-bit stereo WAV.
mod bind;
mod dsp;
pub(crate) mod meter;
mod presets;
pub(crate) use presets::preset_fields;

use crate::{
    Output, R, discovery::name_help, fail, gate::round1, json::*, math::V, motion_diff::round2,
};
use bind::{Ear, Event, Follow, Place, Scene, Space};
use dsp::{Color, Drive, MAX_HZ_FRAC, Mode, SvfMode, Wave};
use meter::{Meter, MeterOut};
use std::{
    f64::consts::{FRAC_1_SQRT_2, LN_10, PI, SQRT_2, TAU},
    io::Write,
    path::Path,
    sync::Arc,
};

/// Control block, samples: parameters, envelopes and geometry are evaluated this often.
const CTL: usize = 32;
/// Render block, frames.
const BLOCK: usize = 1024;
/// A voice whose parts are over stops after a control block peaking below this (-100 dB).
const QUIET: f64 = 1e-5;
/// A modal source is over once its summed mode amplitude is below -90 dB.
const MODAL_FLOOR: f64 = 3.162e-5;
/// A keyed envelope whose last key is at or below this many dB ends there.
const KEY_END_DB: f64 = -60.;
/// Release of a keyed envelope cut by the voice gate: s to fall 60 dB.
const KEY_RELEASE_S: f64 = 0.05;
/// Tails run to -90 dB: 1.5 times the 60 dB fall time.
const TAIL: f64 = 1.5;
/// BS.1770 absolute gate: a layer or mix measured below it is silent, LUFS (or dB peak).
const ABS_GATE: f64 = -70.;
/// Ducking detector RMS window, s.
const DUCK_RMS_S: f64 = 0.01;
/// Speed of sound behind the reverb predelay default, m/s.
const C_MPS: f64 = 343.;
/// Limiter gain counted in `gr_s`: at least 0.01 dB of reduction.
const GR_COUNT: f64 = 0.998_849;
const SR_HZ: [usize; 2] = [8000, 192_000];
/// A request trigger or `source` replaces the preset's instead of adding a second one.
const TRIGGERS: [&str; 3] = ["at_s", "on", "seq"];
const SOURCES: [&str; 5] = ["osc", "noise", "dust", "glottal", "modal"];
const SHAPES: [&str; 5] = ["bar", "plate", "membrane", "bell", "string"];
const FX: [&str; 15] = [
    "lpf", "hpf", "bpf", "notch", "peak", "lp1", "hp1", "comb", "allpass", "delay", "reflect",
    "drive", "formant", "gain", "modal",
];
const SCALES: [(&str, &[i32]); 12] = [
    ("major", &[0, 2, 4, 5, 7, 9, 11]),
    ("minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("harmonic_minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("locrian", &[0, 1, 3, 5, 6, 8, 10]),
    ("pentatonic_major", &[0, 2, 4, 7, 9]),
    ("pentatonic_minor", &[0, 3, 5, 7, 10]),
    ("whole_tone", &[0, 2, 4, 6, 8, 10]),
    ("chromatic", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
];
const LAYER_COLS: [&str; 10] = [
    "id",
    "voices",
    "peak_db",
    "lufs_i",
    "lufs_max_m",
    "centroid_hz",
    "first_s",
    "last_s",
    "gain_applied_db",
    "delay_s",
];
const EVENT_COLS: [&str; 6] = ["layer", "t_s", "src", "vel", "dist_m", "peak_db"];

/// Bindable signals: continuous (from `follow`), then per voice.
#[derive(Clone, Copy)]
enum Signal {
    Speed,
    Distance,
    RadialSpeed,
    Height,
    Throttle,
    T,
    Index,
    Rand,
    NoteHz,
    Vel,
}
const SIGNALS: [&str; 10] = [
    "speed",
    "distance",
    "radial_speed",
    "height",
    "throttle",
    "t",
    "index",
    "rand",
    "note_hz",
    "vel",
];
/// Signal values of one voice, indexed by `Signal`; None = unknown for this voice.
type Sig = [Option<f64>; 10];

/// `adjusted` rows, emitted on the job thread by `execute`: (dotted field, got, used, why).
#[derive(Default)]
struct Notes(Vec<(String, J, J, &'static str)>);

impl Notes {
    /// `field` as errors spell it (`layers[0].x`), reported dotted (`layers.0.x`); once per field and why.
    fn add(&mut self, field: &str, got: J, used: J, why: &'static str) {
        let f = field.replace('[', ".").replace(']', "");
        if !self.0.iter().any(|n| n.0 == f && n.3 == why) {
            self.0.push((f, got, used, why));
        }
    }
}

fn fnum(v: &J, at: &str) -> R<f64> {
    match v {
        J::Num(x) if x.is_finite() => Ok(*x),
        _ => fail(&format!("{at}: expected finite number, got {}", v.got())),
    }
}

fn opt(v: &J, at: &str, d: f64) -> R<f64> {
    if *v == J::Null { Ok(d) } else { fnum(v, at) }
}

fn positive(v: &J, at: &str) -> R<f64> {
    let x = fnum(v, at)?;
    if x > 0. {
        Ok(x)
    } else {
        fail(&format!("{at}: must be > 0, got {x}"))
    }
}

fn positive_or(v: &J, at: &str, d: f64) -> R<f64> {
    if *v == J::Null {
        Ok(d)
    } else {
        positive(v, at)
    }
}

fn vec3(v: &J, at: &str) -> R<V> {
    match v.items() {
        Ok([x, y, z]) => Ok(V(fnum(x, at)?, fnum(y, at)?, fnum(z, at)?)),
        _ => fail(&format!("{at}: expected [x, y, z], got {}", v.got())),
    }
}

/// `[[x, y], ..]`: at least one pair, x never decreasing.
fn pairs(v: &J, at: &str) -> R<Vec<[f64; 2]>> {
    let rows = v.items().map_err(|e| format!("{at}: {e}"))?;
    if rows.is_empty() {
        return fail(&format!("{at}: needs at least one [x, y] pair"));
    }
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(rows.len());
    for (i, r) in rows.iter().enumerate() {
        let a = format!("{at}[{i}]");
        let p = match r.items() {
            Ok([x, y]) => [fnum(x, &a)?, fnum(y, &a)?],
            _ => return fail(&format!("{a}: expected [x, y], got {}", r.got())),
        };
        if let Some(prev) = out.last()
            && p[0] < prev[0]
        {
            return fail(&format!(
                "{a}: {} comes after {}; key times must not decrease",
                p[0], prev[0]
            ));
        }
        out.push(p);
    }
    Ok(out)
}

fn from_db(x: f64) -> f64 {
    10f64.powf(x / 20.)
}

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Lin,
    /// log2 between keys, x pitch, clamped to [0, MAX_HZ_FRAC sr]
    Hz,
}

/// Piecewise linear through `[x, y]` pairs, held outside; log2 in y for Hz between positive values.
fn interp(k: &[[f64; 2]], x: f64, u: Unit) -> f64 {
    let i = k.partition_point(|p| p[0] <= x);
    if i == 0 {
        return k[0][1];
    }
    if i == k.len() {
        return k[i - 1][1];
    }
    let ([x0, y0], [x1, y1]) = (k[i - 1], k[i]);
    let f = (x - x0) / (x1 - x0);
    match u {
        Unit::Hz if y0 > 0. && y1 > 0. => y0 * (y1 / y0).powf(f),
        _ => y0 + (y1 - y0) * f,
    }
}

enum Ctl {
    Num(f64),
    /// [t, v]: timeline s for continuous voices, voice-local s / time_scale for triggered ones
    Keys(Vec<[f64; 2]>),
    /// `map` over signal `from`, one-pole smoothed per control block by `a` in the voice's slot
    /// `slot`; `def` while the signal is missing
    Bind {
        from: usize,
        map: Vec<[f64; 2]>,
        a: f64,
        slot: usize,
        def: f64,
    },
}

/// `$defs/sound_param`.
struct Param {
    c: Ctl,
    unit: Unit,
}

impl Param {
    /// Least and most value it takes, before pitch.
    fn range(&self) -> [f64; 2] {
        match &self.c {
            Ctl::Num(x) => [*x, *x],
            Ctl::Keys(k) | Ctl::Bind { map: k, .. } => {
                k.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |r, p| {
                    [r[0].min(p[1]), r[1].max(p[1])]
                })
            }
        }
    }

    fn v(&self, e: &mut Ev) -> f64 {
        let x = match &self.c {
            Ctl::Num(x) => *x,
            Ctl::Keys(k) => interp(k, e.t, self.unit),
            Ctl::Bind {
                from,
                map,
                a,
                slot,
                def,
            } => {
                let target = e.sig[*from].map_or(*def, |s| interp(map, s, self.unit));
                let y = &mut e.sm[*slot];
                *y = if y.is_nan() {
                    target
                } else {
                    *y + (target - *y) * a
                };
                *y
            }
        };
        match self.unit {
            Unit::Lin => x,
            Unit::Hz => e.hz(x),
        }
    }
}

/// What parameters read in one control block of one voice.
struct Ev<'s> {
    /// key time
    t: f64,
    sig: &'s Sig,
    sm: &'s mut [f64],
    /// Hz factor: pitch_st and vary
    pitch: f64,
    hz_max: f64,
}

impl Ev<'_> {
    fn hz(&self, x: f64) -> f64 {
        (x * self.pitch).clamp(0., self.hz_max)
    }

    /// The voice's seq note (0 outside a seq).
    fn note(&self) -> f64 {
        self.hz(self.sig[Signal::NoteHz as usize].unwrap_or(0.))
    }
}

/// Parse state of one layer.
struct Cx<'n> {
    sr: f64,
    notes: &'n mut Notes,
    /// highest Hz factor of the layer (pitch_st and vary), for the above-Nyquist note
    pitch_hi: f64,
    /// bound fields: (field, signal, value without it)
    binds: Vec<(String, usize, f64)>,
    slots: usize,
}

impl Cx<'_> {
    /// `$defs/sound_param` at `at`; `def` when absent (None: required).
    fn param(&mut self, v: &J, at: &str, def: Option<f64>) -> R<Param> {
        let key = at.rsplit('.').next().unwrap_or(at);
        let unit = if key.ends_with("hz") || key == "f0" {
            Unit::Hz
        } else {
            Unit::Lin
        };
        let c = match (v, def) {
            (J::Null, Some(d)) => Ctl::Num(d),
            (J::Num(_), _) => Ctl::Num(fnum(v, at)?),
            (J::Arr(_), _) => Ctl::Keys(pairs(v, at)?),
            (J::Obj(_), _) => {
                let from = v["from"].s().map_err(|e| format!("{at}.from: {e}"))?;
                let Some(s) = SIGNALS.iter().position(|n| *n == from) else {
                    return fail(&format!(
                        "{at}.from: unknown signal '{from}'{}",
                        name_help(from, SIGNALS)
                    ));
                };
                let map = pairs(&v["map"], &format!("{at}.map"))?;
                let smooth = opt(&v["smooth_s"], &format!("{at}.smooth_s"), 0.05)?;
                let def = def.unwrap_or(map[0][1]);
                self.binds.push((at.into(), s, def));
                self.slots += 1;
                Ctl::Bind {
                    from: s,
                    map,
                    a: if smooth > 0. {
                        1. - (-(CTL as f64) / (smooth * self.sr)).exp()
                    } else {
                        1.
                    },
                    slot: self.slots - 1,
                    def,
                }
            }
            _ => {
                return fail(&format!(
                    "{at}: expected number, [[t, v], ..] or {{from, map}}, got {}",
                    v.got()
                ));
            }
        };
        let p = Param { c, unit };
        if unit == Unit::Hz {
            self.limit(&p, at, [0., f64::INFINITY])?;
        }
        let hi = p.range()[1] * self.pitch_hi;
        if unit == Unit::Hz && hi >= MAX_HZ_FRAC * self.sr {
            self.notes.add(
                at,
                J::Num(round1(hi)),
                J::Num(round1(MAX_HZ_FRAC * self.sr)),
                "above_nyquist",
            );
        }
        Ok(p)
    }

    fn field(&mut self, o: &J, at: &str, k: &str, def: Option<f64>) -> R<Param> {
        self.param(&o[k], &format!("{at}.{k}"), def)
    }

    /// `field` whose synthesis clamps to `[lo, hi]`; see `limit`.
    fn ranged(&mut self, o: &J, at: &str, k: &str, def: Option<f64>, r: [f64; 2]) -> R<Param> {
        let a = format!("{at}.{k}");
        let p = self.param(&o[k], &a, def)?;
        self.limit(&p, &a, r)?;
        Ok(p)
    }

    /// A constant outside `[lo, hi]` is refused; keys or a map leaving it are clamped there at
    /// render, one row per end crossed (their key values are the extremes the render reaches).
    fn limit(&mut self, p: &Param, at: &str, [lo, hi]: [f64; 2]) -> R<()> {
        if let Ctl::Num(x) = p.c {
            if !(lo..=hi).contains(&x) {
                let span = if hi.is_finite() {
                    format!("in [{lo}, {hi}]")
                } else {
                    format!(">= {lo}")
                };
                return fail(&format!("{at}: must be {span}, got {x}"));
            }
            return Ok(());
        }
        let [mn, mx] = p.range();
        if mn < lo {
            self.notes.add(at, J::Num(mn), J::Num(lo), "below_min");
        }
        if mx > hi {
            self.notes.add(at, J::Num(mx), J::Num(hi), "above_max");
        }
        Ok(())
    }
}

/// Part envelope; times are envelope time (voice time / time_scale).
enum Env {
    /// a linear rise; d and r = time to fall 60 dB, exponential; release at the gate
    Adsr {
        a: f64,
        h: f64,
        d: f64,
        s: f64,
        r: f64,
    },
    /// [t, dB]
    Keys(Vec<[f64; 2]>),
}

/// Amplitude after falling for `t` s at 60 dB per `t60` s (0: at once).
fn fall(t: f64, t60: f64) -> f64 {
    if t60 > 0. {
        10f64.powf(-3. * t / t60)
    } else {
        0.
    }
}

impl Env {
    fn parse(v: &J, at: &str) -> R<Self> {
        match v {
            J::Arr(_) => Ok(Env::Keys(pairs(v, at)?)),
            J::Null | J::Obj(_) => {
                let f = |k: &str, d: f64| -> R<f64> {
                    let x = opt(&v[k], &format!("{at}.{k}"), d)?;
                    if x < 0. {
                        fail(&format!("{at}.{k}: must be >= 0, got {x}"))
                    } else {
                        Ok(x)
                    }
                };
                Ok(Env::Adsr {
                    a: f("a", 0.005)?,
                    h: f("h", 0.)?,
                    d: f("d", 0.)?,
                    s: f("s", 1.)?,
                    r: f("r", 0.05)?,
                })
            }
            _ => fail(&format!(
                "{at}: expected {{a, h, d, s, r}} or [[t, db], ..], got {}",
                v.got()
            )),
        }
    }

    /// Amplitude at envelope time `t` for a gate at `g` (infinite: none).
    fn amp(&self, t: f64, g: f64) -> f64 {
        match self {
            &Env::Adsr { a, h, d, s, r } => {
                let on = |t: f64| {
                    if t < a {
                        t / a
                    } else if t < a + h {
                        1.
                    } else {
                        s + (1. - s) * fall(t - a - h, d)
                    }
                };
                if t <= g {
                    on(t)
                } else {
                    on(g) * fall(t - g, r)
                }
            }
            Env::Keys(k) => {
                let last = k[k.len() - 1];
                if t > last[0] && last[1] <= KEY_END_DB {
                    return 0.;
                }
                let v = |t: f64| from_db(interp(k, t, Unit::Lin));
                if t <= g {
                    v(t)
                } else {
                    v(g) * fall(t - g, KEY_RELEASE_S)
                }
            }
        }
    }

    /// Envelope time it is over (-90 dB) for a gate at `g`; infinite while it sustains.
    fn end(&self, g: f64) -> f64 {
        match self {
            &Env::Adsr { a, h, d, s, r } => {
                let rel = g + TAIL * r;
                if s <= 0. {
                    (a + h + TAIL * d).min(rel)
                } else {
                    rel
                }
            }
            Env::Keys(k) => {
                let last = k[k.len() - 1];
                let rel = g + TAIL * KEY_RELEASE_S;
                if last[1] <= KEY_END_DB {
                    last[0].min(rel)
                } else {
                    rel
                }
            }
        }
    }
}

fn parse_color(v: &J, at: &str, what: &str) -> R<Color> {
    match v.s().map_err(|e| format!("{at}: {e}"))? {
        "white" => Ok(Color::White),
        "pink" => Ok(Color::Pink),
        "brown" => Ok(Color::Brown),
        x => fail(&format!(
            "{at}: unknown {what} '{x}'{}",
            name_help(x, ["white", "pink", "brown"])
        )),
    }
}

#[derive(Clone, Copy)]
enum WaveKind {
    Sine,
    Saw,
    Square,
    Triangle,
    Pulse,
}

enum Fm {
    Ratio(Param),
    Hz(Param),
}

struct OscDef {
    wave: WaveKind,
    /// None: the seq note
    hz: Option<Param>,
    duty: Param,
    detune_cents: Vec<f64>,
    spread: f64,
    /// modulator frequency, index (radians)
    fm: Option<(Fm, Param)>,
    /// hz, depth
    am: Option<(Param, Param)>,
}

enum Src {
    Osc(OscDef),
    Noise(Color),
    Dust {
        density: Param,
        decay_ms: Param,
        /// Spectral tilt of the impulse train, as noise.
        color: Color,
    },
    Glottal {
        /// None: the seq note
        f0: Option<Param>,
        oq: Param,
        tilt: Param,
        jitter: Param,
        shimmer: Param,
        sub: Param,
        breath: Param,
    },
    Modal(ModalDef),
}

enum Modes {
    /// `modes: [[hz, t60, amp]]`, ascending in hz
    List(Vec<Mode>),
    Body {
        shape: dsp::Shape,
        mat: dsp::Material,
        size: f64,
        thick: f64,
        aspect: f64,
        hz: Option<f64>,
        strike: [f64; 2],
        n: usize,
    },
}

struct ModalDef {
    modes: Modes,
    max_t60: f64,
    decay_s: Option<f64>,
    /// the request gave `modes` or `hz`: modes it puts above Nyquist are reported
    asked: bool,
}

impl ModalDef {
    fn parse(v: &J, at: &str, cx: &mut Cx) -> R<Self> {
        let modes = if v["modes"] != J::Null {
            let a = format!("{at}.modes");
            let rows = v["modes"].items().map_err(|e| format!("{a}: {e}"))?;
            if rows.is_empty() {
                return fail(&format!("{a}: needs at least one [hz, t60, amp] mode"));
            }
            let mut l = Vec::with_capacity(rows.len());
            for (i, r) in rows.iter().enumerate() {
                let [hz, t60_s, amp] = r.numbers::<3>().map_err(|e| format!("{a}[{i}]: {e}"))?;
                if !(hz > 0. && t60_s > 0. && amp.is_finite()) {
                    return fail(&format!(
                        "{a}[{i}]: needs hz > 0 and t60 > 0, got [{hz}, {t60_s}, {amp}]"
                    ));
                }
                l.push(Mode { hz, t60_s, amp });
            }
            l.sort_by(|a, b| a.hz.total_cmp(&b.hz));
            Modes::List(l)
        } else {
            let shape = match v["shape"].s().map_err(|e| format!("{at}.shape: {e}"))? {
                "bar" => dsp::Shape::Bar,
                "plate" => dsp::Shape::Plate,
                "membrane" => dsp::Shape::Membrane,
                "bell" => dsp::Shape::Bell,
                "string" => dsp::Shape::Str,
                x => {
                    return fail(&format!(
                        "{at}.shape: unknown shape '{x}'{}",
                        name_help(x, SHAPES)
                    ));
                }
            };
            let mat = match &v["material"] {
                J::Str(m) => dsp::material(m).ok_or_else(|| {
                    format!(
                        "{at}.material: unknown material '{m}'{}",
                        name_help(m, dsp::MATERIALS.iter().map(|x| x.0))
                    )
                })?,
                J::Obj(_) => {
                    let m = &v["material"];
                    let g = |k: &str| fnum(&m[k], &format!("{at}.material.{k}"));
                    dsp::Material {
                        e: g("E")?,
                        rho: g("rho")?,
                        eta: g("eta")?,
                        contact_ms: g("contact_ms")?,
                    }
                }
                m => {
                    return fail(&format!(
                        "{at}.material: expected a material name or {{E, rho, eta, contact_ms}}, got {}",
                        m.got()
                    ));
                }
            };
            if !(mat.e > 0. && mat.rho > 0. && mat.eta >= 0. && mat.contact_ms >= 0.) {
                return fail(&format!(
                    "{at}.material: needs E, rho > 0 and eta, contact_ms >= 0"
                ));
            }
            let size = positive(&v["size_m"], &format!("{at}.size_m"))?;
            let thick = positive_or(&v["thickness_m"], &format!("{at}.thickness_m"), size / 20.)?;
            let aspect = positive_or(&v["aspect"], &format!("{at}.aspect"), 0.7)?;
            let strike = match &v["strike"] {
                J::Null => [0.37, 0.41],
                s => s.numbers::<2>().map_err(|e| format!("{at}.strike: {e}"))?,
            };
            let n = v["n"].opt_u(16).map_err(|e| format!("{at}.n: {e}"))?;
            let cap = match shape {
                dsp::Shape::Bell => 8,
                dsp::Shape::Membrane => 24,
                _ => n,
            };
            if v["n"] != J::Null && n > cap {
                cx.notes
                    .add(&format!("{at}.n"), num(n), num(cap), "shape_limit");
            }
            let hz = match &v["hz"] {
                J::Null => None,
                h => Some(positive(h, &format!("{at}.hz"))?),
            };
            Modes::Body {
                shape,
                mat,
                size,
                thick,
                aspect,
                hz,
                strike,
                n,
            }
        };
        let decay_s = match &v["decay_s"] {
            J::Null => None,
            d => Some(positive(d, &format!("{at}.decay_s"))?),
        };
        Ok(Self {
            modes,
            max_t60: positive_or(&v["max_t60_s"], &format!("{at}.max_t60_s"), 4.)?,
            decay_s,
            asked: v["modes"] != J::Null || v["hz"] != J::Null,
        })
    }

    /// Modes of one strike at `speed` m/s; Hz x `pf`, T60 x `ts`.
    fn modes(&self, speed: f64, pf: f64, ts: f64) -> Vec<Mode> {
        let mut m: Vec<Mode> = match &self.modes {
            Modes::List(l) => {
                let k = self.decay_s.map_or(1., |d| d / l[0].t60_s);
                l.iter()
                    .map(|x| Mode {
                        hz: x.hz,
                        t60_s: x.t60_s * k,
                        amp: x.amp * speed,
                    })
                    .collect()
            }
            &Modes::Body {
                shape,
                mut mat,
                size,
                thick,
                aspect,
                hz,
                strike,
                n,
            } => {
                if let Some(d) = self.decay_s {
                    // eta that gives the lowest mode a T60 of decay_s
                    let f1 = dsp::modal_modes(
                        shape,
                        &mat,
                        size,
                        thick,
                        aspect,
                        hz,
                        strike,
                        1.,
                        f64::INFINITY,
                        1,
                    )[0]
                    .hz;
                    mat.eta = 3. * LN_10 / (PI * f1 * d);
                }
                dsp::modal_modes(
                    shape,
                    &mat,
                    size,
                    thick,
                    aspect,
                    hz,
                    strike,
                    speed,
                    self.max_t60,
                    n,
                )
            }
        };
        for x in &mut m {
            x.hz *= pf;
            x.t60_s *= ts;
        }
        m
    }

    /// Time to fall 90 dB, s.
    fn ring(&self, speed: f64, pf: f64, ts: f64) -> f64 {
        TAIL * self
            .modes(speed, pf, ts)
            .iter()
            .map(|m| m.t60_s)
            .fold(0., f64::max)
    }
}

#[derive(Clone, Copy)]
enum SvfKind {
    Lp,
    Hp,
    Bp,
    Notch,
    Peak,
}

/// One `reflect` tap: delay s, linear gain, low-pass Hz.
struct Tap {
    s: f64,
    gain: f64,
    lp_hz: Option<f64>,
}

enum Fx {
    Svf {
        kind: SvfKind,
        hz: Param,
        q: Param,
        db: Param,
    },
    One {
        hp: bool,
        hz: Param,
    },
    /// loop s (from `hz`: follows pitch), feedback, damping Hz
    Comb {
        s: f64,
        pitched: bool,
        g: f64,
        damp_hz: Option<f64>,
    },
    Allpass {
        s: f64,
        g: f64,
    },
    Delay {
        s: Param,
        max_s: f64,
        fb: Param,
        mix: Param,
        hz: Option<Param>,
    },
    Reflect(Vec<Tap>),
    Drive {
        db: Param,
        shape: Drive,
        mix: Param,
    },
    Formant {
        tract: Param,
        open: Param,
        front: Param,
        bw: Param,
        n: usize,
        fixed: Option<Vec<[f64; 2]>>,
    },
    Gain(Param),
    Modal(ModalDef),
}

/// One `$defs/sound_fx` (`{kind: {..}}`); `c` = speed of sound for `reflect.dist_m`.
fn fx(cx: &mut Cx, v: &J, at: &str, c: f64) -> R<Fx> {
    let o = v.obj().map_err(|e| format!("{at}: {e}"))?;
    let (k, b) = match o.iter().next() {
        Some(kv) if o.len() == 1 => kv,
        _ => {
            return fail(&format!(
                "{at}: expected one effect key, e.g. {{\"lpf\": {{\"hz\": 800}}}}"
            ));
        }
    };
    let a = format!("{at}.{k}");
    let below1 = |key: &str, d: f64| -> R<f64> {
        let g = opt(&b[key], &format!("{a}.{key}"), d)?;
        if g.abs() < 1. {
            Ok(g)
        } else {
            fail(&format!("{a}.{key}: must be in (-1, 1), got {g}"))
        }
    };
    Ok(match k.as_str() {
        "lpf" | "hpf" | "bpf" | "notch" | "peak" => Fx::Svf {
            kind: match k.as_str() {
                "lpf" => SvfKind::Lp,
                "hpf" => SvfKind::Hp,
                "bpf" => SvfKind::Bp,
                "notch" => SvfKind::Notch,
                _ => SvfKind::Peak,
            },
            hz: cx.field(b, &a, "hz", None)?,
            q: cx.ranged(b, &a, "q", Some(FRAC_1_SQRT_2), [1e-3, f64::INFINITY])?,
            db: cx.field(b, &a, "db", Some(0.))?,
        },
        "lp1" | "hp1" => Fx::One {
            hp: k == "hp1",
            hz: cx.field(b, &a, "hz", None)?,
        },
        "comb" => {
            let (s, pitched) = match (&b["hz"], &b["delay_s"]) {
                (J::Null, J::Null) => return fail(&format!("{a}: give hz or delay_s")),
                (h, J::Null) => (1. / positive(h, &format!("{a}.hz"))?, true),
                (J::Null, d) => (positive(d, &format!("{a}.delay_s"))?, false),
                _ => return fail(&format!("{a}: give hz or delay_s, not both")),
            };
            let damp_hz = match &b["damp_hz"] {
                J::Null => None,
                d => Some(positive(d, &format!("{a}.damp_hz"))?),
            };
            Fx::Comb {
                s,
                pitched,
                g: below1("feedback", 0.5)?,
                damp_hz,
            }
        }
        "allpass" => Fx::Allpass {
            s: positive(&b["delay_s"], &format!("{a}.delay_s"))?,
            g: below1("g", 0.5)?,
        },
        "delay" => {
            let s = cx.field(b, &a, "s", None)?;
            let [lo, hi] = s.range();
            if lo < 0. {
                return fail(&format!("{a}.s: must be >= 0, got {lo}"));
            }
            let fb = cx.field(b, &a, "feedback", Some(0.))?;
            if fb.range().iter().any(|g| g.abs() >= 1.) {
                return fail(&format!("{a}.feedback: must stay in (-1, 1)"));
            }
            Fx::Delay {
                s,
                max_s: hi,
                fb,
                mix: cx.field(b, &a, "mix", Some(0.5))?,
                hz: match b["hz"] {
                    J::Null => None,
                    _ => Some(cx.field(b, &a, "hz", None)?),
                },
            }
        }
        "reflect" => {
            let mut taps = vec![];
            for (i, t) in b
                .items()
                .map_err(|e| format!("{a}: {e}"))?
                .iter()
                .enumerate()
            {
                let ta = format!("{a}[{i}]");
                let s = match (&t["dist_m"], &t["delay_s"]) {
                    (J::Null, d) => positive(d, &format!("{ta}.delay_s"))?,
                    (d, J::Null) => 2. * positive(d, &format!("{ta}.dist_m"))? / c,
                    _ => return fail(&format!("{ta}: give dist_m or delay_s, not both")),
                };
                taps.push(Tap {
                    s,
                    gain: from_db(opt(&t["gain_db"], &format!("{ta}.gain_db"), 0.)?),
                    lp_hz: match &t["lp_hz"] {
                        J::Null => None,
                        h => Some(positive(h, &format!("{ta}.lp_hz"))?),
                    },
                });
            }
            Fx::Reflect(taps)
        }
        "drive" => Fx::Drive {
            db: cx.field(b, &a, "db", Some(0.))?,
            shape: match b["shape"].s().unwrap_or("soft") {
                "soft" => Drive::Soft,
                "hard" => Drive::Hard,
                "fold" => Drive::Fold,
                x => {
                    return fail(&format!(
                        "{a}.shape: unknown shape '{x}'{}",
                        name_help(x, ["soft", "hard", "fold"])
                    ));
                }
            },
            mix: cx.field(b, &a, "mix", Some(1.))?,
        },
        "formant" => {
            let fixed = match &b["formants"] {
                J::Null => None,
                f => {
                    let mut l = vec![];
                    for (i, r) in f
                        .items()
                        .map_err(|e| format!("{a}.formants: {e}"))?
                        .iter()
                        .enumerate()
                    {
                        l.push(
                            r.numbers::<2>()
                                .map_err(|e| format!("{a}.formants[{i}]: {e}"))?,
                        );
                    }
                    Some(l)
                }
            };
            let tract = cx.field(b, &a, "tract_m", Some(0.17))?;
            if tract.range()[0] <= 0. {
                return fail(&format!("{a}.tract_m: must be > 0"));
            }
            let n = b["n"].opt_u(5).map_err(|e| format!("{a}.n: {e}"))?;
            let top = match &fixed {
                Some(l) => l.iter().map(|p| p[0]).fold(0., f64::max) * cx.pitch_hi,
                None => dsp::formants(tract.range()[0], 1., 1., 1., n)
                    .iter()
                    .map(|p| p.0)
                    .fold(0., f64::max),
            };
            let asked = ["tract_m", "n", "formants"]
                .iter()
                .any(|k| b[*k] != J::Null);
            if asked && top >= MAX_HZ_FRAC * cx.sr {
                cx.notes.add(
                    &a,
                    J::Num(round1(top)),
                    J::Num(round1(MAX_HZ_FRAC * cx.sr)),
                    "above_nyquist",
                );
            }
            Fx::Formant {
                tract,
                open: cx.field(b, &a, "open", Some(0.5))?,
                front: cx.field(b, &a, "front", Some(0.5))?,
                bw: cx.field(b, &a, "bw_scale", Some(1.))?,
                n,
                fixed,
            }
        }
        "gain" => Fx::Gain(cx.field(b, &a, "db", Some(0.))?),
        "modal" => Fx::Modal(ModalDef::parse(b, &a, cx)?),
        x => {
            return fail(&format!("{at}: unknown effect '{x}'{}", name_help(x, FX)));
        }
    })
}

fn fx_list(cx: &mut Cx, v: &J, at: &str, c: f64) -> R<Vec<Fx>> {
    let mut out = vec![];
    for (i, f) in v
        .list()
        .map_err(|e| format!("{at}: {e}"))?
        .iter()
        .enumerate()
    {
        out.push(fx(cx, f, &format!("{at}[{i}]"), c)?);
    }
    Ok(out)
}

/// `$defs/sound_source`: one of osc (its fields beside `osc`), noise, dust, glottal, modal.
fn source(cx: &mut Cx, v: &J, at: &str, seq: bool) -> R<Src> {
    v.obj().map_err(|e| format!("{at}: {e}"))?;
    let kinds: Vec<&str> = SOURCES.into_iter().filter(|k| v[*k] != J::Null).collect();
    let &[kind] = kinds.as_slice() else {
        return fail(&format!("{at}: give exactly one of {}", SOURCES.join(", ")));
    };
    let a = format!("{at}.{kind}");
    Ok(match kind {
        "osc" => {
            let wave = match v["osc"].s().map_err(|e| format!("{a}: {e}"))? {
                "sine" => WaveKind::Sine,
                "saw" => WaveKind::Saw,
                "square" => WaveKind::Square,
                "triangle" => WaveKind::Triangle,
                "pulse" => WaveKind::Pulse,
                x => {
                    return fail(&format!(
                        "{a}: unknown wave '{x}'{}",
                        name_help(x, ["sine", "saw", "square", "triangle", "pulse"])
                    ));
                }
            };
            let hz = match (&v["hz"], &v["note"]) {
                (J::Null, J::Null) if seq => None,
                (J::Null, J::Null) => {
                    return fail(&format!("{at}.hz: required (or note, or a seq trigger)"));
                }
                (J::Null, n) => {
                    let s = n.s().map_err(|e| format!("{at}.note: {e}"))?;
                    let hz = note_hz(s).ok_or_else(|| {
                        format!("{at}.note: expected a note name like A4, got {s:?}")
                    })?;
                    Some(Param {
                        c: Ctl::Num(hz),
                        unit: Unit::Hz,
                    })
                }
                (h, _) => Some(cx.param(h, &format!("{at}.hz"), None)?),
            };
            let detune_cents = match &v["detune_cents"] {
                J::Null => vec![0.],
                J::Arr(d) if !d.is_empty() => {
                    let mut out = vec![];
                    for (i, x) in d.iter().enumerate() {
                        out.push(fnum(x, &format!("{at}.detune_cents[{i}]"))?);
                    }
                    out
                }
                x => vec![fnum(x, &format!("{at}.detune_cents"))?],
            };
            let fm = match &v["fm"] {
                J::Null => None,
                f => {
                    let fa = format!("{at}.fm");
                    let freq = match (&f["ratio"], &f["hz"]) {
                        (J::Null, J::Null) => return fail(&format!("{fa}: give ratio or hz")),
                        (_, J::Null) => Fm::Ratio(cx.field(f, &fa, "ratio", None)?),
                        (J::Null, _) => Fm::Hz(cx.field(f, &fa, "hz", None)?),
                        _ => return fail(&format!("{fa}: give ratio or hz, not both")),
                    };
                    Some((freq, cx.field(f, &fa, "index", Some(1.))?))
                }
            };
            let am = match &v["am"] {
                J::Null => None,
                m => {
                    let ma = format!("{at}.am");
                    Some((
                        cx.field(m, &ma, "hz", None)?,
                        cx.ranged(m, &ma, "depth", Some(1.), [0., 1.])?,
                    ))
                }
            };
            Src::Osc(OscDef {
                wave,
                hz,
                duty: cx.ranged(v, at, "duty", Some(0.5), [0., 1.])?,
                detune_cents,
                spread: opt(&v["spread"], &format!("{at}.spread"), 0.)?,
                fm,
                am,
            })
        }
        "noise" => Src::Noise(parse_color(&v["noise"], &a, "noise")?),
        "dust" => {
            let d = &v["dust"];
            Src::Dust {
                density: cx.field(d, &a, "density_hz", None)?,
                decay_ms: cx.ranged(d, &a, "decay_ms", Some(1.), [1e-3, f64::INFINITY])?,
                color: match d["color"] {
                    J::Null => Color::White,
                    _ => parse_color(&d["color"], &format!("{a}.color"), "color")?,
                },
            }
        }
        "glottal" => {
            let g = &v["glottal"];
            Src::Glottal {
                f0: match g["f0"] {
                    J::Null if seq => None,
                    _ => Some(cx.field(g, &a, "f0", None)?),
                },
                oq: cx.ranged(g, &a, "oq", Some(0.6), [0., 1.])?,
                tilt: cx.field(g, &a, "tilt_hz", Some(1500.))?,
                jitter: cx.ranged(g, &a, "jitter_pct", Some(0.5), [0., f64::INFINITY])?,
                shimmer: cx.field(g, &a, "shimmer_db", Some(0.3))?,
                sub: cx.ranged(g, &a, "sub", Some(0.), [0., 1.])?,
                breath: cx.ranged(g, &a, "breath", Some(0.), [0., f64::INFINITY])?,
            }
        }
        _ => Src::Modal(ModalDef::parse(&v["modal"], &a, cx)?),
    })
}

/// `parts.<name>`: source -> envelope and gain -> chain.
struct Part {
    src: Src,
    chain: Vec<Fx>,
    env: Env,
    gain_db: Param,
    ch: usize,
    /// from the part name: editing one part keeps the others' noise
    salt: u32,
}

fn part(cx: &mut Cx, name: &str, v: &J, at: &str, seq: bool, c: f64) -> R<Part> {
    let src = source(cx, &v["source"], &format!("{at}.source"), seq)?;
    let chain = fx_list(cx, &v["chain"], &format!("{at}.chain"), c)?;
    let stereo = match &v["stereo"] {
        J::Null => false,
        s => s.flag().map_err(|e| format!("{at}.stereo: {e}"))?,
    };
    let ch = if stereo || matches!(&src, Src::Osc(o) if o.spread > 0.) {
        2
    } else {
        1
    };
    let env = Env::parse(&v["env"], &format!("{at}.env"))?;
    if let Env::Keys(k) = &env {
        let (lo, hi) = k
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), k| {
                (lo.min(k[1]), hi.max(k[1]))
            });
        // a curve within one decibel cannot be heard: these are amplitudes
        if lo >= 0. && hi <= 1. && lo < hi {
            let db = |x: f64| {
                J::Num(if x > 0. {
                    (200. * x.log10()).round() / 10.
                } else {
                    KEY_END_DB
                })
            };
            let meant = arr(k.iter().map(|k| arr([J::Num(k[0]), db(k[1])])));
            let read = format!("dB, so almost flat; as amplitudes: {}", meant.dump());
            cx.notes.add(
                &format!("{at}.env"),
                v["env"].clone(),
                st(&read),
                "keys_are_db",
            );
        }
    }
    Ok(Part {
        src,
        chain,
        env,
        gain_db: cx.field(v, at, "gain_db", Some(0.))?,
        ch,
        salt: hash(&[name.as_bytes()]),
    })
}

struct Duck {
    by: Vec<usize>,
    /// linear gain while ducked
    floor: f64,
    /// threshold as mean square
    thr2: f64,
    att: f64,
    rel: f64,
}

#[derive(Clone, Copy)]
enum Level {
    Lufs(f64),
    Peak(f64),
}

/// One voice of a layer: when, from where, how it varies.
struct VoiceSpec {
    /// first sample: onset plus a fixed propagation delay
    at: usize,
    /// emission time, timeline s
    t_on: f64,
    /// what spawned it: `at_s.k`, the event name, `seq.k`; empty for a continuous voice
    src: String,
    triggered: bool,
    seed: u32,
    /// voice-local s the gate closes (infinite: none)
    gate: f64,
    sig: Sig,
    vel: f64,
    /// vary pitch factor; `pf0` adds pitch_st at the onset (for what is tuned once per voice)
    pf: f64,
    pf0: f64,
    /// vary gain, linear
    gain: f64,
    ts: f64,
    place: Place,
    /// local s when every part is over (infinite: never)
    end: f64,
}

struct Layer {
    source_key: String,
    id: String,
    parts: Vec<Part>,
    chain: Vec<Fx>,
    ch: usize,
    gain_db: Param,
    pan: Param,
    width: Param,
    pitch_st: Param,
    /// None: the voice's own velocity (seq step)
    velocity: Option<Param>,
    space: Space,
    follow: Option<Follow>,
    duck: Option<Duck>,
    level: Option<Level>,
    voices: Vec<VoiceSpec>,
    slots: usize,
}

/// A voice before placement.
struct Onset<'s> {
    t: f64,
    src: String,
    gate: f64,
    vel: f64,
    note: Option<f64>,
    ev: Option<&'s Event>,
}

/// What every layer's parse reads.
struct Ctx<'a> {
    sr: f64,
    seed: u32,
    scene: &'a Scene,
    ids: &'a [&'a str],
    reverbs: &'a [String],
    /// duration when known before the voices (given, or from trajectories)
    known: Option<f64>,
}

/// FNV-1a: voice seeds from (seed, layer id, voice index), so editing one layer keeps the others' noise.
fn hash(parts: &[&[u8]]) -> u32 {
    let mut h = 0x811c_9dc5_u32;
    for &b in parts.iter().flat_map(|p| p.iter()) {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    h
}

fn sub(seed: u32, k: usize) -> u32 {
    hash(&[&seed.to_le_bytes()[..], &(k as u32).to_le_bytes()[..]])
}

/// `*` any run, `?` any one byte.
fn glob(p: &[u8], s: &[u8]) -> bool {
    match p.split_first() {
        None => s.is_empty(),
        Some((&b'*', rest)) => (0..=s.len()).any(|i| glob(rest, &s[i..])),
        Some((&c, rest)) => s
            .split_first()
            .is_some_and(|(&h, t)| (c == b'?' || c == h) && glob(rest, t)),
    }
}

/// "A4" = 440 Hz, 12-TET: letter, optional # or b, octave.
fn note_hz(s: &str) -> Option<f64> {
    let mut c = s.chars();
    let base = match c.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = c.as_str();
    let (acc, oct) = match rest.chars().next() {
        Some('#') => (1, &rest[1..]),
        Some('b') => (-1, &rest[1..]),
        _ => (0, rest),
    };
    let midi = 12 * (oct.parse::<i32>().ok()? + 1) + base + acc;
    Some(440. * 2f64.powf((midi - 69) as f64 / 12.))
}

/// `on`: event rows whose name matches `match`; `kind` filters the rows marked enter or exit.
fn events<'s>(sc: &'s Scene, o: &J, at: &str, gate: f64, out: &mut Vec<Onset<'s>>) -> R<()> {
    if !sc.has_events {
        return fail(&format!(
            "{at}: no events source; give shots[].events or shots[].vfx_triggers"
        ));
    }
    let pat = o["match"].s().map_err(|e| format!("{at}.match: {e}"))?;
    let kind = match o["kind"].s().unwrap_or("enter") {
        k @ ("enter" | "exit" | "all") => k,
        x => {
            return fail(&format!(
                "{at}.kind: got {x:?}; expected enter, exit or all"
            ));
        }
    };
    let delay = opt(&o["delay_s"], &format!("{at}.delay_s"), 0.)?;
    let shot = match &o["shot"] {
        J::Null => None,
        s => Some(s.u().map_err(|e| format!("{at}.shot: {e}"))?),
    };
    let before = out.len();
    for e in &sc.events {
        let gain = if let Ok(preset) = o["_impact"].s() {
            let Some((material, impulse)) = &e.impact else {
                continue;
            };
            if material != preset {
                continue;
            }
            (impulse / o["_ref_ns"].f()?).min(1.).sqrt()
        } else {
            1.
        };
        let k = e.kind.as_deref();
        if glob(pat.as_bytes(), e.name.as_bytes())
            && shot.is_none_or(|s| s == e.shot)
            && (kind == "all" || !matches!(k, Some("enter" | "exit")) || k == Some(kind))
        {
            out.push(Onset {
                t: e.t + delay,
                src: e.name.clone(),
                gate,
                vel: gain,
                note: None,
                ev: Some(e),
            });
        }
    }
    if out.len() == before {
        let mut names: Vec<String> = sc
            .events
            .iter()
            .map(|e| match &e.kind {
                Some(k) => format!("{}:{k}@{}", e.name, e.shot),
                None => format!("{}@{}", e.name, e.shot),
            })
            .collect();
        names.sort_unstable();
        names.dedup();
        let more = names.len().saturating_sub(12);
        names.truncate(12);
        return fail(&format!(
            "{at}.match: '{pat}' (kind {kind}{}) matches no event; events (name:kind@shot): [{}]{}",
            shot.map_or(String::new(), |s| format!(", shot {s}")),
            names.join(", "),
            if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            }
        ));
    }
    Ok(())
}

/// `seq`: every step x chord degree, looped every `loop_beats` until the timeline ends.
fn seq_onsets(
    s: &J,
    at: &str,
    length: Option<f64>,
    known: Option<f64>,
    out: &mut Vec<Onset<'_>>,
) -> R<()> {
    let beat = 60. / positive(&s["bpm"], &format!("{at}.bpm"))?;
    let root = match &s["root"] {
        J::Str(n) => note_hz(n)
            .ok_or_else(|| format!("{at}.root: expected a note name like A2, got {n:?}"))?,
        r => positive(r, &format!("{at}.root"))?,
    };
    let sname = s["scale"].s().unwrap_or("major");
    let Some(&(_, scale)) = SCALES.iter().find(|x| x.0 == sname) else {
        return fail(&format!(
            "{at}.scale: unknown scale '{sname}'{}",
            name_help(sname, SCALES.iter().map(|x| x.0))
        ));
    };
    let int = |v: &J, a: &str| -> R<i32> {
        let x = fnum(v, a)?;
        if x.fract() == 0. && x.abs() < 1e6 {
            Ok(x as i32)
        } else {
            fail(&format!("{a}: degree must be an integer, got {x}"))
        }
    };
    let mut chord = vec![];
    match &s["chord"] {
        J::Null => chord.push(0),
        v => {
            for (k, d) in v
                .items()
                .map_err(|e| format!("{at}.chord: {e}"))?
                .iter()
                .enumerate()
            {
                chord.push(int(d, &format!("{at}.chord[{k}]"))?);
            }
        }
    }
    let rows = s["steps"].items().map_err(|e| format!("{at}.steps: {e}"))?;
    if rows.is_empty() {
        return fail(&format!(
            "{at}.steps: needs at least one [beat, degree, beats, vel] step"
        ));
    }
    let mut steps = Vec::with_capacity(rows.len());
    for (k, r) in rows.iter().enumerate() {
        let a = format!("{at}.steps[{k}]");
        let v = r.items().map_err(|e| format!("{a}: {e}"))?;
        if !(3..=4).contains(&v.len()) {
            return fail(&format!(
                "{a}: expected [beat, degree, beats, vel?], got {} items",
                v.len()
            ));
        }
        steps.push((
            fnum(&v[0], &format!("{a}[0]"))?,
            int(&v[1], &format!("{a}[1]"))?,
            fnum(&v[2], &format!("{a}[2]"))?,
            v.get(3).map_or(Ok(1.), |x| fnum(x, &format!("{a}[3]")))?,
        ));
    }
    let lb = opt(&s["loop_beats"], &format!("{at}.loop_beats"), 0.)?;
    let reps = if lb > 0. {
        let Some(d) = known else {
            return fail(&format!(
                "{at}.loop_beats: a loop needs duration_s or shots[].trajectory"
            ));
        };
        (d / (lb * beat)).ceil() as usize
    } else {
        1
    };
    let n = scale.len() as i32;
    for r in 0..reps {
        for (k, &(b, deg, beats, vel)) in steps.iter().enumerate() {
            let t = (r as f64 * lb + b) * beat;
            if known.is_some_and(|d| t >= d) {
                continue;
            }
            for c in &chord {
                let d = deg + c;
                let semi = scale[d.rem_euclid(n) as usize] + 12 * d.div_euclid(n);
                out.push(Onset {
                    t,
                    src: format!("seq.{k}"),
                    gate: length.unwrap_or(beats * beat),
                    vel,
                    note: Some(root * 2f64.powf(semi as f64 / 12.)),
                    ev: None,
                });
            }
        }
    }
    Ok(())
}

/// Where a voice sounds from: static distance; else (continuous) the followed path; else
/// (triggered) the event position, the event's actor or the followed actor at the onset, held.
/// `spaced`: the layer gives `space`, so a missing position is reported.
#[allow(clippy::too_many_arguments)]
fn locate(
    sc: &Scene,
    space: &Space,
    o: &Onset,
    follow: Option<&str>,
    path: Option<&Follow>,
    sig: &mut Sig,
    notes: &mut Notes,
    at: &str,
    spaced: bool,
) -> Place {
    if let Some(f) = space.static_place() {
        sig[Signal::Distance as usize] = Some(f.dist);
        return Place::Fixed(f);
    }
    if let Some(p) = path {
        // filled by the ear every control block
        for s in [
            Signal::Speed,
            Signal::Distance,
            Signal::RadialSpeed,
            Signal::Height,
        ] {
            sig[s as usize] = Some(0.);
        }
        if p.throttle {
            sig[Signal::Throttle as usize] = Some(0.);
        }
        return Place::Follow;
    }
    let geo = match o.ev {
        Some(e) => match (e.pos, e.actor.as_deref()) {
            (Some(p), _) => {
                let g = sc.at_point(Some(e.shot), p, e.t);
                if g.is_none() {
                    notes.add(
                        &format!("{at}.on"),
                        st(&e.name),
                        J::Null,
                        "listener_missing",
                    );
                }
                g
            }
            (None, Some(a)) => sc.at_actor(Some(e.shot), a, e.t),
            // Needs N2: sensor rows carry no position yet
            (None, None) => match follow {
                Some(lb) => sc.at_actor(Some(e.shot), lb, e.t),
                None => {
                    if spaced {
                        notes.add(
                            &format!("{at}.on"),
                            st(&e.name),
                            J::Null,
                            "event_position_missing",
                        );
                    }
                    None
                }
            },
        },
        None => follow.and_then(|lb| sc.at_actor(None, lb, o.t)),
    };
    match geo {
        Some(g) => {
            g.signals(sig);
            Place::Fixed(space.place(&g))
        }
        None => Place::Off,
    }
}

type ReverbSends = Vec<(usize, f64)>;

/// `layers[i]` after the preset merge; also returns its sends (reverb, level) and `modal` rows.
fn layer(c: &Ctx, l: &J, i: usize, notes: &mut Notes) -> R<(Layer, ReverbSends, Vec<J>)> {
    let at = format!("layers[{i}]");
    let id = c.ids[i];
    let ts = positive_or(&l["time_scale"], &format!("{at}.time_scale"), 1.)?;
    let mut vary = [0.; 3];
    for (x, k) in vary.iter_mut().zip(["pitch_cents", "gain_db", "time_pct"]) {
        *x = opt(&l["vary"][k], &format!("{at}.vary.{k}"), 0.)?.abs();
    }
    if vary[2] >= 100. {
        return fail(&format!(
            "{at}.vary.time_pct: must be < 100, got {}",
            vary[2]
        ));
    }
    let mut cx = Cx {
        sr: c.sr,
        notes: &mut *notes,
        pitch_hi: 1.,
        binds: vec![],
        slots: 0,
    };
    let pitch_st = cx.field(l, &at, "pitch_st", Some(0.))?;
    cx.pitch_hi = 2f64.powf((pitch_st.range()[1] + vary[0] / 100.) / 12.);
    let space = Space::parse(&l["space"], &format!("{at}.space"), c.sr)?;
    let trig: Vec<&str> = TRIGGERS.into_iter().filter(|k| l[*k] != J::Null).collect();
    if trig.len() > 1 {
        return fail(&format!(
            "{at}: give one trigger of at_s, on, seq; got {}",
            trig.join(", ")
        ));
    }
    let seq = trig.first() == Some(&"seq");
    let defs: Vec<(String, String, J)> = match (&l["source"], &l["parts"]) {
        (J::Null, J::Null) => return fail(&format!("{at}: give parts, source or preset")),
        (J::Null, p) => p
            .obj()
            .map_err(|e| format!("{at}.parts: {e}"))?
            .iter()
            .map(|(k, v)| (k.clone(), format!("{at}.parts.{k}"), v.clone()))
            .collect(),
        (s, J::Null) => vec![(
            "main".into(),
            at.clone(),
            obj([
                ("source", s.clone()),
                ("env", l["env"].clone()),
                ("stereo", l["stereo"].clone()),
            ]),
        )],
        _ => return fail(&format!("{at}: give parts or source, not both")),
    };
    let mut parts = Vec::with_capacity(defs.len());
    for (name, pa, v) in &defs {
        parts.push(part(&mut cx, name, v, pa, seq, space.c)?);
    }
    let chain = fx_list(&mut cx, &l["chain"], &format!("{at}.chain"), space.c)?;
    let ch = if parts.iter().any(|p| p.ch == 2) {
        2
    } else {
        1
    };
    if ch == 1 && l["width"] != J::Null {
        cx.notes.add(
            &format!("{at}.width"),
            l["width"].clone(),
            J::Null,
            "mono_layer",
        );
    }
    let gain_db = cx.field(l, &at, "gain_db", Some(0.))?;
    let pan = cx.ranged(l, &at, "pan", Some(0.), [-1., 1.])?;
    let width = cx.field(l, &at, "width", Some(1.))?;
    let velocity = match l["velocity"] {
        J::Null => None,
        _ => Some(cx.field(l, &at, "velocity", None)?),
    };
    let follow_label = match &l["follow"] {
        J::Null => None,
        v => {
            let label = v.s().map_err(|e| format!("{at}.follow: {e}"))?;
            let labels = c.scene.labels();
            if !labels.contains(&label) {
                return fail(&format!(
                    "{at}.follow: no shot trajectory has actor '{label}'{}",
                    name_help(label, labels)
                ));
            }
            if space.distance_m.is_some() {
                cx.notes.add(
                    &format!("{at}.follow"),
                    st(label),
                    J::Null,
                    "static_distance",
                );
                None
            } else {
                Some(label)
            }
        }
    };
    let follow = match follow_label {
        Some(lb) if trig.is_empty() => {
            let boom = match l["space"]["sonic_boom"] {
                J::Null => l["preset"].s().ok() == Some("turbulent_jet"),
                J::Bool(on) => on,
                _ => return fail(&format!("{at}.space.sonic_boom: expected boolean")),
            };
            let path = c.scene.follow(
                lb,
                &space,
                boom,
                c.sr,
                c.known.map_or(0, |d| (d * c.sr).round() as usize),
            );
            if path.absent {
                cx.notes.add(
                    &format!("{at}.follow"),
                    st(lb),
                    J::Null,
                    "actor_absent_in_active_shot",
                );
            }
            let xf = &l["space"]["cut_xfade_s"];
            if *xf != J::Null && !c.scene.has_cuts() {
                // Needs N1: trajectory_out carries no camera.cut yet; breaks come from 0.9c only
                cx.notes.add(
                    &format!("{at}.space.cut_xfade_s"),
                    xf.clone(),
                    J::Null,
                    "trajectory_has_no_cuts",
                );
            }
            Some(path)
        }
        _ => None,
    };
    let mut sends = vec![];
    if l["sends"] != J::Null {
        for (name, lv) in l["sends"].obj().map_err(|e| format!("{at}.sends: {e}"))? {
            let a = format!("{at}.sends.{name}");
            let Some(r) = c.reverbs.iter().position(|n| n == name) else {
                return fail(&format!(
                    "{a}: no reverb '{name}'{}",
                    name_help(name, c.reverbs.iter().map(String::as_str))
                ));
            };
            sends.push((r, fnum(lv, &a)?));
        }
    }
    let duck = match &l["duck"] {
        J::Null => None,
        d => {
            let a = format!("{at}.duck");
            let mut by = vec![];
            for (k, b) in d["by"]
                .items()
                .map_err(|e| format!("{a}.by: {e}"))?
                .iter()
                .enumerate()
            {
                let name = b.s().map_err(|e| format!("{a}.by[{k}]: {e}"))?;
                let Some(x) = c.ids.iter().position(|n| *n == name) else {
                    return fail(&format!(
                        "{a}.by[{k}]: no layer '{name}'{}",
                        name_help(name, c.ids.iter().copied())
                    ));
                };
                by.push(x);
            }
            let g = |k: &str, df: f64| opt(&d[k], &format!("{a}.{k}"), df);
            let coef = |t: f64| {
                if t > 0. { (-1. / (t * c.sr)).exp() } else { 0. }
            };
            Some(Duck {
                by,
                floor: from_db(-g("depth_db", 9.)?.abs()),
                thr2: 10f64.powf(g("threshold_db", -40.)? / 10.),
                att: coef(g("attack_s", 0.005)?),
                rel: coef(g("release_s", 0.25)?),
            })
        }
    };
    let level = match &l["level"] {
        J::Null => None,
        v => Some(match (&v["lufs"], &v["peak_db"]) {
            (J::Null, J::Null) | (J::Num(_), J::Num(_)) => {
                return fail(&format!("{at}.level: give one of lufs, peak_db"));
            }
            (x, J::Null) => Level::Lufs(fnum(x, &format!("{at}.level.lufs"))?),
            (_, x) => Level::Peak(fnum(x, &format!("{at}.level.peak_db"))?),
        }),
    };
    let length = match &l["length_s"] {
        J::Null => None,
        v => Some(positive(v, &format!("{at}.length_s"))?),
    };
    let gate = length.unwrap_or(f64::INFINITY);
    let onset = |t: f64, src: String| Onset {
        t,
        src,
        gate,
        vel: 1.,
        note: None,
        ev: None,
    };
    let mut on: Vec<Onset> = vec![];
    match trig.first().copied() {
        None => on.push(onset(0., String::new())),
        Some("at_s") => match &l["at_s"] {
            J::Arr(a) => {
                for (k, x) in a.iter().enumerate() {
                    on.push(onset(
                        fnum(x, &format!("{at}.at_s[{k}]"))?,
                        format!("at_s.{k}"),
                    ));
                }
            }
            x => on.push(onset(fnum(x, &format!("{at}.at_s"))?, "at_s".into())),
        },
        Some("on") => events(c.scene, &l["on"], &format!("{at}.on"), gate, &mut on)?,
        Some(_) => seq_onsets(&l["seq"], &format!("{at}.seq"), length, c.known, &mut on)?,
    }
    on.sort_by(|a, b| a.t.total_cmp(&b.t));
    let mut voices = Vec::with_capacity(on.len());
    for (vi, o) in on.into_iter().enumerate() {
        let seed = hash(&[
            &c.seed.to_le_bytes()[..],
            id.as_bytes(),
            &(vi as u32).to_le_bytes()[..],
        ]);
        let mut r = dsp::Noise::new(seed);
        let pf = 2f64.powf(vary[0] * r.white() / 1200.);
        let vts = ts * (1. + vary[2] / 100. * r.white());
        let gain = from_db(vary[1] * r.white());
        let mut sig: Sig = [None; 10];
        sig[Signal::T as usize] = Some(o.t);
        sig[Signal::Index as usize] = Some(vi as f64);
        sig[Signal::Rand as usize] = Some(r.unit());
        sig[Signal::NoteHz as usize] = o.note;
        sig[Signal::Vel as usize] = Some(o.vel);
        let place = locate(
            c.scene,
            &space,
            &o,
            follow_label,
            follow.as_ref(),
            &mut sig,
            cx.notes,
            &at,
            l["space"] != J::Null,
        );
        if space.has_occluders() && matches!(place, Place::Off) {
            return fail(&format!(
                "{at}.space.occluders: provide distance_m or a source position and shot trajectory"
            ));
        }
        if let Some(v) = o.ev.and_then(|e| e.speed) {
            sig[Signal::Speed as usize] = Some(v);
        }
        for (f, s, d) in &cx.binds {
            if sig[*s].is_none() {
                cx.notes
                    .add(f, st(SIGNALS[*s]), J::Num(*d), "signal_missing");
            }
        }
        let t0 = o.t
            + match &place {
                Place::Fixed(f) => f.tau,
                _ => 0.,
            };
        if t0 < 0. {
            cx.notes.add(
                &format!("{at}.{}", trig.first().unwrap_or(&"at_s")),
                J::Num(round2(o.t)),
                J::Null,
                "before_timeline_start",
            );
            continue;
        }
        let pf0 = {
            let mut sm = vec![f64::NAN; cx.slots];
            let mut e = Ev {
                t: 0.,
                sig: &sig,
                sm: &mut sm,
                pitch: 1.,
                hz_max: f64::INFINITY,
            };
            pf * 2f64.powf(pitch_st.v(&mut e) / 12.)
        };
        let speed = sig[Signal::Speed as usize].unwrap_or(1.);
        let end = parts
            .iter()
            .map(|p| {
                let env = p.env.end(o.gate / vts) * vts;
                match &p.src {
                    Src::Modal(m) => env.min(m.ring(speed, pf0, vts)),
                    _ => env,
                }
            })
            .fold(0., f64::max);
        voices.push(VoiceSpec {
            at: (t0 * c.sr).round() as usize,
            t_on: o.t,
            src: o.src,
            triggered: !trig.is_empty(),
            seed,
            gate: o.gate,
            sig,
            vel: o.vel,
            pf,
            pf0,
            gain,
            ts: vts,
            place,
            end,
        });
    }
    let mut modal = vec![];
    if let Some(v) = voices.first() {
        let speed = v.sig[Signal::Speed as usize].unwrap_or(1.);
        let mut row = |label: String, field: String, m: &ModalDef| {
            let modes = m.modes(speed, v.pf0, v.ts);
            if m.asked
                && let Some(x) = modes.iter().find(|x| x.hz >= 0.5 * c.sr)
            {
                cx.notes
                    .add(&field, J::Num(x.hz.round()), J::Null, "above_nyquist");
            }
            let top = &modes[..modes.len().min(3)];
            modal.push(arr([
                st(id),
                st(&label),
                arr(top.iter().map(|x| J::Num(x.hz.round()))),
                arr(top.iter().map(|x| J::Num(round2(x.t60_s)))),
            ]));
        };
        for ((name, pa, _), p) in defs.iter().zip(&parts) {
            if let Src::Modal(m) = &p.src {
                row(name.clone(), format!("{pa}.source.modal"), m);
            }
            for (k, f) in p.chain.iter().enumerate() {
                if let Fx::Modal(m) = f {
                    row(
                        format!("{name}.chain.{k}"),
                        format!("{pa}.chain[{k}].modal"),
                        m,
                    );
                }
            }
        }
        for (k, f) in chain.iter().enumerate() {
            if let Fx::Modal(m) = f {
                row(format!("chain.{k}"), format!("{at}.chain[{k}].modal"), m);
            }
        }
    }
    // Sends, ducking and level normalization are applied after synthesis.
    let mut source = l.clone();
    if let J::Obj(fields) = &mut source {
        for name in ["sends", "duck", "level"] {
            fields.remove(name);
        }
    }
    let mut hash = crate::batch::sha256::Hash::new()?;
    hash.add(&c.seed.to_le_bytes())?;
    hash.add(&c.known.map_or(0, f64::to_bits).to_le_bytes())?;
    if l["on"] != J::Null || l["follow"] != J::Null {
        hash.add(c.scene.source_digest.as_bytes())?;
    }
    hash.add(source.dump().as_bytes())?;
    let lay = Layer {
        source_key: hash.finish()?,
        id: id.into(),
        parts,
        chain,
        ch,
        gain_db,
        pan,
        width,
        pitch_st,
        velocity,
        space,
        follow,
        duck,
        level,
        voices,
        slots: cx.slots,
    };
    Ok((lay, sends, modal))
}

/// Layers ordered so that every layer comes after the layers its `duck.by` names.
fn duck_order(layers: &[Layer], ids: &[&str]) -> R<Vec<usize>> {
    fn by(l: &Layer) -> &[usize] {
        match &l.duck {
            Some(d) => &d.by,
            None => &[],
        }
    }
    let mut wait: Vec<usize> = layers.iter().map(|l| by(l).len()).collect();
    let mut ready: Vec<usize> = (0..layers.len()).filter(|&i| wait[i] == 0).rev().collect();
    let mut order = Vec::with_capacity(layers.len());
    while let Some(i) = ready.pop() {
        order.push(i);
        for (k, l) in layers.iter().enumerate() {
            for _ in by(l).iter().filter(|&&b| b == i) {
                wait[k] -= 1;
                if wait[k] == 0 {
                    ready.push(k);
                }
            }
        }
    }
    if let Some(a) = (0..layers.len()).find(|&a| wait[a] > 0) {
        let b = by(&layers[a])
            .iter()
            .copied()
            .find(|&b| wait[b] > 0)
            .unwrap_or(a);
        return fail(&format!(
            "layers[{a}].duck.by: '{}' and '{}' duck each other (cycle)",
            ids[a], ids[b]
        ));
    }
    Ok(order)
}

struct Reverb {
    size: f64,
    rt60: f64,
    damp_hz: f64,
    predelay: f64,
    width: f64,
    ret: f64,
    /// (layer, send level)
    from: Vec<(usize, f64)>,
}

struct MeterCfg {
    hop_s: f64,
    silence_db: f64,
    silence_min_s: f64,
    bands: Vec<f64>,
    max_rows: usize,
    per_layer: bool,
}

struct Plan {
    cache_limit: usize,
    sr: f64,
    sr_u: u32,
    /// frames
    n: usize,
    output: Option<String>,
    scene: Scene,
    layers: Vec<Layer>,
    order: Vec<usize>,
    reverbs: Vec<Reverb>,
    gain_db: f64,
    /// ceiling dB, lookahead s, release s
    limiter: Option<[f64; 3]>,
    target_lufs: Option<f64>,
    meter: MeterCfg,
    notes: Notes,
    modal: Vec<J>,
}

/// The whole request, parsed; every reject happens here, before any work.
fn plan(j: &J) -> R<Plan> {
    let mut notes = Notes::default();
    let sr_u = j["sample_rate"]
        .opt_u(48_000)
        .map_err(|e| format!("sample_rate: {e}"))?;
    if !(SR_HZ[0]..=SR_HZ[1]).contains(&sr_u) {
        return fail(&format!(
            "sample_rate: {sr_u} outside {}..{}",
            SR_HZ[0], SR_HZ[1]
        ));
    }
    let sr = sr_u as f64;
    let seed = j["seed"].opt_u(1).map_err(|e| format!("seed: {e}"))? as u32;
    let output = if j["dry_run"] == J::Bool(true) {
        None
    } else {
        Some(
            j["output"]
                .s()
                .map_err(|e| format!("output: {e}; give output or dry_run: true"))?
                .to_owned(),
        )
    };
    let scene = Scene::parse(j, &mut notes)?;
    let given = match &j["duration_s"] {
        J::Null => None,
        d => Some(positive(d, "duration_s")?),
    };
    let known = given.or(scene.end_s);
    let (mut names, mut reverbs) = (vec![], vec![]);
    if j["reverbs"] != J::Null {
        for (name, r) in j["reverbs"].obj().map_err(|e| format!("reverbs: {e}"))? {
            let a = format!("reverbs.{name}");
            let f = |k: &str, d: f64| opt(&r[k], &format!("{a}.{k}"), d);
            let size = positive_or(&r["size_m"], &format!("{a}.size_m"), 8.)?;
            let rt60 = match &r["rt60_s"] {
                J::Null => dsp::sabine_rt60(
                    size,
                    positive_or(&r["absorption"], &format!("{a}.absorption"), 0.3)?,
                ),
                v => positive(v, &format!("{a}.rt60_s"))?,
            };
            let predelay = f("predelay_s", 0.3 * size / C_MPS)?;
            if predelay < 0. {
                return fail(&format!("{a}.predelay_s: must be >= 0, got {predelay}"));
            }
            reverbs.push(Reverb {
                size,
                rt60,
                damp_hz: positive_or(&r["damp_hz"], &format!("{a}.damp_hz"), 5000.)?,
                predelay,
                width: f("width", 1.)?,
                ret: from_db(f("return_db", 0.)?),
                from: vec![],
            });
            names.push(name.clone());
        }
    }
    let raws = j["layers"].items().map_err(|e| format!("layers: {e}"))?;
    if raws.is_empty() {
        return fail("layers: needs at least one layer");
    }
    let mut merged = Vec::with_capacity(raws.len());
    for (i, raw) in raws.iter().enumerate() {
        if raw["impact_ref_ns"] != J::Null {
            let reference = positive(&raw["impact_ref_ns"], "impact_ref_ns")?;
            if ["preset", "parts", "source", "at_s", "seq", "on"]
                .iter()
                .any(|k| raw[k] != J::Null)
            {
                return fail("impact_ref_ns replaces preset, source, parts and triggers");
            }
            let mut materials = std::collections::BTreeSet::new();
            for (preset, _) in scene.events.iter().filter_map(|e| e.impact.as_ref()) {
                if !matches!(
                    preset.as_str(),
                    "impact" | "impact_glass" | "impact_stone" | "impact_wood"
                ) {
                    return fail("unknown impact_preset");
                }
                materials.insert(preset);
            }
            if materials.is_empty() {
                return fail("impact_ref_ns needs shots[].events with impact and impulse_ns");
            }
            for material in materials {
                let mut l = raw.clone();
                l["id"] = st(&format!("{}_{}", raw["id"].s()?, material));
                let mut base = presets::preset(material)?;
                if let J::Obj(b) = &mut base {
                    for k in TRIGGERS {
                        b.remove(k);
                    }
                }
                crate::film::fill(&mut l, &base);
                l["on"] = obj([
                    ("match", st("*")),
                    ("_impact", st(material)),
                    ("_ref_ns", J::Num(reference)),
                ]);
                merged.push(l);
            }
            continue;
        }
        let mut l = raw.clone();
        if raw["preset"] != J::Null {
            let a = format!("layers[{i}].preset");
            let name = raw["preset"].s().map_err(|e| format!("{a}: {e}"))?;
            let mut base = presets::preset(name).map_err(|e| format!("{a}: {e}"))?;
            if let J::Obj(b) = &mut base {
                if TRIGGERS.iter().any(|k| raw[*k] != J::Null) {
                    for k in TRIGGERS {
                        b.remove(k);
                    }
                }
                if raw["source"] != J::Null {
                    b.remove("parts");
                }
            }
            crate::film::fill(&mut l, &base);
        }
        merged.push(l);
    }
    let mut ids: Vec<&str> = Vec::with_capacity(merged.len());
    for (i, l) in merged.iter().enumerate() {
        let id = l["id"].s().map_err(|e| format!("layers[{i}].id: {e}"))?;
        if let Some(k) = ids.iter().position(|x| *x == id) {
            return fail(&format!("layers[{i}].id: '{id}' is also layers[{k}].id"));
        }
        ids.push(id);
    }
    let c = Ctx {
        sr,
        seed,
        scene: &scene,
        ids: &ids,
        reverbs: &names,
        known,
    };
    let (mut layers, mut modal) = (Vec::with_capacity(merged.len()), vec![]);
    for (i, l) in merged.iter().enumerate() {
        let (lay, sends, rows) = layer(&c, l, i, &mut notes)?;
        for (r, lv) in sends {
            reverbs[r].from.push((i, lv));
        }
        modal.extend(rows);
        layers.push(lay);
    }
    let d = match known {
        Some(d) => d,
        None => {
            let end = layers
                .iter()
                .flat_map(|l| &l.voices)
                .map(|v| v.at as f64 / sr + v.end)
                .fold(f64::NEG_INFINITY, f64::max);
            if !(end.is_finite() && end > 0.) {
                return fail(
                    "duration_s: give duration_s or shots[].trajectory (no voice of the request ends by itself)",
                );
            }
            end
        }
    };
    let n = (d * sr).round() as usize;
    let max_n = (u32::MAX as usize - 36) / 4;
    if n == 0 || n > max_n {
        return fail(&format!(
            "duration_s: {d} s at {sr_u} Hz gives {n} frames; a WAV holds 1..{max_n}"
        ));
    }
    for (i, l) in layers.iter_mut().enumerate() {
        let requested = l.voices.len();
        l.voices.retain(|v| v.at < n);
        if requested != l.voices.len() {
            notes.add(
                &format!("layers[{i}].voices"),
                num(requested),
                num(l.voices.len()),
                "after_timeline_end",
            );
        }
    }
    let order = duck_order(&layers, &ids)?;
    let m = &j["meter"];
    let bands = match &m["bands_hz"] {
        J::Null => meter::BANDS_HZ.to_vec(),
        b => {
            let mut v: Vec<f64> = vec![];
            for (k, x) in b
                .items()
                .map_err(|e| format!("meter.bands_hz: {e}"))?
                .iter()
                .enumerate()
            {
                let hz = positive(x, &format!("meter.bands_hz[{k}]"))?;
                if v.last().is_some_and(|&p| hz <= p) {
                    return fail(&format!("meter.bands_hz[{k}]: edges must increase"));
                }
                v.push(hz);
            }
            v
        }
    };
    let mc = MeterCfg {
        hop_s: positive_or(&m["hop_s"], "meter.hop_s", meter::default_hop_s(d))?,
        silence_db: opt(&m["silence_db"], "meter.silence_db", meter::SILENCE_DB)?,
        silence_min_s: opt(
            &m["silence_min_s"],
            "meter.silence_min_s",
            meter::SILENCE_MIN_S,
        )?,
        bands,
        max_rows: m["max_event_rows"]
            .opt_u(usize::MAX)
            .map_err(|e| format!("meter.max_event_rows: {e}"))?,
        per_layer: match &m["per_layer"] {
            J::Null => false,
            p => p.flag().map_err(|e| format!("meter.per_layer: {e}"))?,
        },
    };
    let ms = &j["master"];
    let f = |k: &str, d: f64| opt(&ms[k], &format!("master.{k}"), d);
    let (look, release) = (f("lookahead_s", 0.0015)?, f("release_s", 0.05)?);
    if look < 0. || release < 0. {
        return fail(&format!(
            "master: lookahead_s and release_s must be >= 0, got {look}, {release}"
        ));
    }
    // an explicit null turns the limiter off
    let limiter = match ms.obj().ok().and_then(|o| o.get("limiter_db")) {
        Some(J::Null) => None,
        v => Some([
            opt(v.unwrap_or(&J::Null), "master.limiter_db", -1.)?,
            look,
            release,
        ]),
    };
    let target_lufs = match &ms["target_lufs"] {
        J::Null => None,
        t => Some(fnum(t, "master.target_lufs")?),
    };
    Ok(Plan {
        cache_limit: crate::system::cache_budget().shared,
        sr,
        sr_u: sr_u as u32,
        n,
        output,
        layers,
        order,
        reverbs,
        gain_db: f("gain_db", 0.)?,
        limiter,
        target_lufs,
        meter: mc,
        notes,
        modal,
        scene,
    })
}

// ---------------------------------------------------------------- render

/// Linear per-sample ramp to a control-block target; a NaN start jumps to the first target.
#[derive(Clone, Copy)]
struct Ramp {
    cur: f64,
    step: f64,
}

impl Ramp {
    fn new(v: f64) -> Self {
        Self { cur: v, step: 0. }
    }

    fn to(&mut self, target: f64) {
        if self.cur.is_nan() {
            self.cur = target;
            self.step = 0.;
        } else {
            self.step = (target - self.cur) / CTL as f64;
        }
    }

    fn next(&mut self) -> f64 {
        let v = self.cur;
        self.cur += self.step;
        v
    }
}

fn inc(hz: f64, max: f64, sr: f64) -> u32 {
    (hz.clamp(0., max) / sr * 4_294_967_296.) as u32
}

/// One unison oscillator with its FM modulator and pan gains.
struct Uni {
    o: dsp::Osc,
    m: dsp::Osc,
    ratio: f64,
    inc: u32,
    minc: u32,
    pan: [f64; 2],
}

enum SrcRt {
    Osc {
        units: Vec<Uni>,
        am: dsp::Osc,
        w: Wave,
        idx: f64,
        ainc: u32,
        depth: f64,
        norm: f64,
    },
    Noise(Vec<dsp::Noise>, Color),
    Dust {
        d: Vec<dsp::Dust>,
        p: f64,
        decay: f64,
        color: Color,
    },
    Glottal {
        g: dsp::Glottal,
        lp: dsp::OnePole,
        /// f0, oq, jitter %, shimmer dB, sub, breath
        v: [f64; 6],
        sr: f64,
    },
    Modal {
        m: dsp::Modal,
        kick: bool,
    },
}

impl SrcRt {
    fn new(def: &Src, ch: usize, seed: u32, sr: f64, pf0: f64, ts: f64, speed: f64) -> Self {
        match def {
            Src::Osc(o) => {
                let n = o.detune_cents.len();
                SrcRt::Osc {
                    units: o
                        .detune_cents
                        .iter()
                        .enumerate()
                        .map(|(i, c)| {
                            let p = if n > 1 {
                                o.spread * (2. * i as f64 / (n - 1) as f64 - 1.)
                            } else {
                                0.
                            };
                            let th = (p.clamp(-1., 1.) + 1.) * PI / 4.;
                            Uni {
                                o: dsp::Osc::new(sub(seed, i)),
                                m: dsp::Osc::new(0),
                                ratio: 2f64.powf(c / 1200.),
                                inc: 0,
                                minc: 0,
                                pan: if o.spread > 0. {
                                    [th.cos(), th.sin()]
                                } else {
                                    [1., 1.]
                                },
                            }
                        })
                        .collect(),
                    am: dsp::Osc::new(0),
                    w: Wave::Sine,
                    idx: 0.,
                    ainc: 0,
                    depth: 0.,
                    norm: 1. / (n as f64).sqrt(),
                }
            }
            Src::Noise(c) => {
                SrcRt::Noise((0..ch).map(|k| dsp::Noise::new(sub(seed, k))).collect(), *c)
            }
            Src::Dust { color, .. } => SrcRt::Dust {
                d: (0..ch).map(|k| dsp::Dust::new(sub(seed, k))).collect(),
                p: 0.,
                decay: 0.,
                color: *color,
            },
            Src::Glottal { .. } => SrcRt::Glottal {
                g: dsp::Glottal::new(seed),
                lp: dsp::OnePole::default(),
                v: [0.; 6],
                sr,
            },
            Src::Modal(m) => SrcRt::Modal {
                m: dsp::Modal::new(&m.modes(speed, pf0, ts), sr),
                kick: true,
            },
        }
    }

    fn control(&mut self, def: &Src, e: &mut Ev, sr: f64) {
        match (def, self) {
            (
                Src::Osc(o),
                SrcRt::Osc {
                    units,
                    w,
                    idx,
                    ainc,
                    depth,
                    ..
                },
            ) => {
                let hz = match &o.hz {
                    Some(p) => p.v(e),
                    None => e.note(),
                };
                *w = match o.wave {
                    WaveKind::Sine => Wave::Sine,
                    WaveKind::Saw => Wave::Saw,
                    WaveKind::Square => Wave::Square,
                    WaveKind::Triangle => Wave::Triangle,
                    WaveKind::Pulse => Wave::Pulse(o.duty.v(e).clamp(0., 1.)),
                };
                let (mut ratio, mut mhz) = (0., None);
                *idx = 0.;
                match &o.fm {
                    Some((Fm::Ratio(r), i)) => {
                        ratio = r.v(e);
                        *idx = i.v(e);
                    }
                    Some((Fm::Hz(h), i)) => {
                        mhz = Some(h.v(e));
                        *idx = i.v(e);
                    }
                    None => {}
                }
                for u in units.iter_mut() {
                    let f = hz * u.ratio;
                    u.inc = inc(f, e.hz_max, sr);
                    u.minc = inc(mhz.unwrap_or(f * ratio), e.hz_max, sr);
                }
                if let Some((h, d)) = &o.am {
                    *ainc = inc(h.v(e), e.hz_max, sr);
                    *depth = d.v(e).clamp(0., 1.);
                }
            }
            (
                Src::Dust {
                    density, decay_ms, ..
                },
                SrcRt::Dust { p, decay, .. },
            ) => {
                *p = (density.v(e) / sr).clamp(0., 1.);
                *decay = (-1000. / (decay_ms.v(e).max(1e-3) * sr)).exp();
            }
            (
                Src::Glottal {
                    f0,
                    oq,
                    tilt,
                    jitter,
                    shimmer,
                    sub,
                    breath,
                },
                SrcRt::Glottal { lp, v, .. },
            ) => {
                let hz = match f0 {
                    Some(p) => p.v(e),
                    None => e.note(),
                };
                *v = [
                    hz,
                    oq.v(e).clamp(0., 1.),
                    jitter.v(e).max(0.),
                    shimmer.v(e),
                    sub.v(e).clamp(0., 1.),
                    breath.v(e).max(0.),
                ];
                lp.set(tilt.v(e), sr);
            }
            // noise and modal sources take nothing per block
            _ => {}
        }
    }

    fn tick(&mut self) -> [f64; 2] {
        match self {
            SrcRt::Osc {
                units,
                am,
                w,
                idx,
                ainc,
                depth,
                norm,
            } => {
                let mut y = [0.; 2];
                for u in units.iter_mut() {
                    let pm = if *idx != 0. {
                        *idx * u.m.tick(Wave::Sine, u.minc, 0.)
                    } else {
                        0.
                    };
                    let x = u.o.tick(*w, u.inc, pm);
                    y[0] += x * u.pan[0];
                    y[1] += x * u.pan[1];
                }
                let a = if *depth != 0. {
                    1. - *depth * (0.5 - 0.5 * am.tick(Wave::Sine, *ainc, 0.))
                } else {
                    1.
                };
                [y[0] * *norm * a, y[1] * *norm * a]
            }
            SrcRt::Noise(n, c) => {
                let mut y = [0.; 2];
                for (y, n) in y.iter_mut().zip(n.iter_mut()) {
                    *y = match c {
                        Color::White => n.white(),
                        Color::Pink => n.pink(),
                        Color::Brown => n.brown(),
                    };
                }
                y
            }
            SrcRt::Dust { d, p, decay, color } => {
                let mut y = [0.; 2];
                for (y, d) in y.iter_mut().zip(d.iter_mut()) {
                    *y = d.tick_colored(*p, *decay, *color);
                }
                y
            }
            SrcRt::Glottal { g, lp, v, sr } => {
                let x = lp.lp(g.tick(v[0], v[1], v[2], v[3], v[4], v[5], *sr));
                [x, x]
            }
            SrcRt::Modal { m, kick } => {
                let x = m.tick(if *kick { 1. } else { 0. });
                *kick = false;
                [x, x]
            }
        }
    }
}

enum St {
    Svf(Vec<dsp::Svf>, SvfMode),
    One(Vec<dsp::OnePole>, bool),
    Comb(Vec<dsp::Comb>),
    Allpass(Vec<dsp::Allpass>),
    Delay {
        lines: Vec<dsp::DelayLine>,
        lp: Vec<dsp::OnePole>,
        d: f64,
        fb: f64,
        mix: f64,
        lp_on: bool,
    },
    Reflect {
        lines: Vec<dsp::DelayLine>,
        /// delay samples, gain, low-pass on
        taps: Vec<(f64, f64, bool)>,
        lp: Vec<Vec<dsp::OnePole>>,
    },
    Drive {
        gain: f64,
        mix: f64,
        shape: Drive,
    },
    Formant(Vec<dsp::Formant>),
    Gain(f64),
    Modal(Vec<dsp::Modal>),
}

/// One effect of a chain in one voice; state per channel.
struct FxRt<'p> {
    def: &'p Fx,
    st: St,
}

impl<'p> FxRt<'p> {
    fn new(def: &'p Fx, ch: usize, sr: f64, pf0: f64, ts: f64, speed: f64) -> Self {
        let st = match def {
            Fx::Svf { .. } => St::Svf(vec![dsp::Svf::new(); ch], SvfMode::Lp),
            Fx::One { hp, .. } => St::One(vec![dsp::OnePole::default(); ch], *hp),
            Fx::Comb {
                s,
                pitched,
                g,
                damp_hz,
            } => {
                let d = ((if *pitched { s / pf0 } else { *s }) * sr).round().max(1.) as usize;
                let damp =
                    damp_hz.map_or(0., |h| (-TAU * (h * pf0).min(MAX_HZ_FRAC * sr) / sr).exp());
                St::Comb((0..ch).map(|_| dsp::Comb::new(d, *g, damp)).collect())
            }
            Fx::Allpass { s, g } => St::Allpass(
                (0..ch)
                    .map(|_| dsp::Allpass::new((s * sr).round().max(1.) as usize, *g, 0.))
                    .collect(),
            ),
            Fx::Delay { max_s, .. } => St::Delay {
                lines: (0..ch)
                    .map(|_| dsp::DelayLine::new((max_s * sr).ceil() as usize + 2))
                    .collect(),
                lp: vec![dsp::OnePole::default(); ch],
                d: 1.,
                fb: 0.,
                mix: 0.,
                lp_on: false,
            },
            Fx::Reflect(taps) => {
                let max = taps.iter().map(|t| t.s).fold(0., f64::max);
                St::Reflect {
                    lines: (0..ch)
                        .map(|_| dsp::DelayLine::new((max * sr).ceil() as usize + 2))
                        .collect(),
                    taps: taps
                        .iter()
                        .map(|t| ((t.s * sr).max(1.), t.gain, t.lp_hz.is_some()))
                        .collect(),
                    lp: (0..ch)
                        .map(|_| {
                            taps.iter()
                                .map(|t| {
                                    let mut f = dsp::OnePole::default();
                                    if let Some(h) = t.lp_hz {
                                        f.set((h * pf0).min(MAX_HZ_FRAC * sr), sr);
                                    }
                                    f
                                })
                                .collect()
                        })
                        .collect(),
                }
            }
            Fx::Drive { shape, .. } => St::Drive {
                gain: 1.,
                mix: 1.,
                shape: *shape,
            },
            Fx::Formant { .. } => St::Formant(vec![dsp::Formant::default(); ch]),
            Fx::Gain(_) => St::Gain(1.),
            Fx::Modal(m) => {
                let modes = m.modes(speed, pf0, ts);
                St::Modal((0..ch).map(|_| dsp::Modal::new(&modes, sr)).collect())
            }
        };
        FxRt { def, st }
    }

    fn control(&mut self, e: &mut Ev, sr: f64) {
        match (self.def, &mut self.st) {
            (Fx::Svf { kind, hz, q, db }, St::Svf(f, m)) => {
                let (h, q) = (hz.v(e), q.v(e).max(1e-3));
                for s in f.iter_mut() {
                    s.set(h, q, sr);
                }
                *m = match kind {
                    SvfKind::Lp => SvfMode::Lp,
                    SvfKind::Hp => SvfMode::Hp,
                    SvfKind::Bp => SvfMode::Bp,
                    SvfKind::Notch => SvfMode::Notch,
                    SvfKind::Peak => SvfMode::Peak(db.v(e)),
                };
            }
            (Fx::One { hz, .. }, St::One(f, _)) => {
                let h = hz.v(e);
                for s in f.iter_mut() {
                    s.set(h, sr);
                }
            }
            (
                Fx::Delay { s, fb, mix, hz, .. },
                St::Delay {
                    lp,
                    d,
                    fb: g,
                    mix: m,
                    lp_on,
                    ..
                },
            ) => {
                *d = (s.v(e) * sr).max(1.);
                *g = fb.v(e).clamp(-0.999, 0.999);
                *m = mix.v(e);
                if let Some(h) = hz {
                    let h = h.v(e);
                    for f in lp.iter_mut() {
                        f.set(h, sr);
                    }
                    *lp_on = true;
                }
            }
            (Fx::Drive { db, mix, .. }, St::Drive { gain, mix: m, .. }) => {
                *gain = from_db(db.v(e));
                *m = mix.v(e);
            }
            (
                Fx::Formant {
                    tract,
                    open,
                    front,
                    bw,
                    n,
                    fixed,
                },
                St::Formant(f),
            ) => {
                let bands: Vec<(f64, f64)> = match fixed {
                    Some(l) => l.iter().map(|p| (e.hz(p[0]), p[1])).collect(),
                    None => dsp::formants(tract.v(e).max(1e-3), open.v(e), front.v(e), bw.v(e), *n),
                };
                for x in f.iter_mut() {
                    x.set(&bands, sr);
                }
            }
            (Fx::Gain(g), St::Gain(x)) => *x = from_db(g.v(e)),
            // comb, allpass, reflect and modal are tuned once per voice
            _ => {}
        }
    }

    fn tick(&mut self, x: f64, c: usize) -> f64 {
        match &mut self.st {
            St::Svf(f, m) => f[c].tick(x, *m),
            St::One(f, hp) => {
                if *hp {
                    f[c].hp(x)
                } else {
                    f[c].lp(x)
                }
            }
            St::Comb(f) => f[c].tick(x),
            St::Allpass(f) => f[c].tick(x),
            St::Delay {
                lines,
                lp,
                d,
                fb,
                mix,
                lp_on,
            } => {
                // read before the push: the wet sample is d samples old after it
                let w = lines[c].read(*d - 1.);
                let back = if *lp_on { lp[c].lp(w) } else { w };
                lines[c].push(x + *fb * back);
                x + (w - x) * *mix
            }
            St::Reflect { lines, taps, lp } => {
                let line = &mut lines[c];
                line.push(x);
                let mut y = x;
                for (&(d, g, on), f) in taps.iter().zip(lp[c].iter_mut()) {
                    let r = line.read(d);
                    y += g * if on { f.lp(r) } else { r };
                }
                y
            }
            St::Drive { gain, mix, shape } => x + (dsp::drive(x, *gain, *shape) - x) * *mix,
            St::Formant(f) => f[c].tick(x),
            St::Gain(g) => x * *g,
            St::Modal(m) => m[c].tick(x),
        }
    }
}

struct PartRt<'p> {
    def: &'p Part,
    src: SrcRt,
    chain: Vec<FxRt<'p>>,
    ch: usize,
    env: Ramp,
    gain: Ramp,
    /// local s the envelope is over
    end: f64,
}

impl PartRt<'_> {
    fn control(&mut self, e: &mut Ev, et: f64, gate: f64, sr: f64) {
        self.src.control(&self.def.src, e, sr);
        for f in &mut self.chain {
            f.control(e, sr);
        }
        self.env.to(self.def.env.amp(et, gate));
        self.gain.to(from_db(self.def.gain_db.v(e)));
    }

    fn over(&self, t: f64) -> bool {
        t >= self.end
            || matches!(&self.src, SrcRt::Modal { m, kick: false } if m.silent(MODAL_FLOOR))
    }

    fn tick(&mut self) -> [f64; 2] {
        let g = self.env.next() * self.gain.next();
        let mut y = self.src.tick();
        for (c, y) in y.iter_mut().enumerate().take(self.ch) {
            let mut x = *y * g;
            for f in &mut self.chain {
                x = f.tick(x, c);
            }
            *y = x;
        }
        if self.ch == 1 {
            y[1] = y[0];
        }
        y
    }
}

struct Voice<'p> {
    lay: &'p Layer,
    spec: &'p VoiceSpec,
    /// index in the layer's voices, for the peak table
    vi: usize,
    parts: Vec<PartRt<'p>>,
    chain: Vec<FxRt<'p>>,
    ear: Ear<'p>,
    sig: Sig,
    /// smoothed binding values, NaN until first read
    sm: Vec<f64>,
    pos: usize,
    k: usize,
    g: Ramp,
    pan: [Ramp; 2],
    width: f64,
    /// peak of the current control block before space
    blk: f64,
    peak: f64,
    done: bool,
}

impl<'p> Voice<'p> {
    fn new(lay: &'p Layer, spec: &'p VoiceSpec, vi: usize, scene: &'p Scene, sr: f64) -> Self {
        let speed = spec.sig[Signal::Speed as usize].unwrap_or(1.);
        let fxs = |defs: &'p [Fx], ch: usize| -> Vec<FxRt<'p>> {
            defs.iter()
                .map(|f| FxRt::new(f, ch, sr, spec.pf0, spec.ts, speed))
                .collect()
        };
        let gate = spec.gate / spec.ts;
        Voice {
            parts: lay
                .parts
                .iter()
                .map(|p| PartRt {
                    def: p,
                    src: SrcRt::new(
                        &p.src,
                        p.ch,
                        spec.seed ^ p.salt,
                        sr,
                        spec.pf0,
                        spec.ts,
                        speed,
                    ),
                    chain: fxs(&p.chain, p.ch),
                    ch: p.ch,
                    env: Ramp::new(p.env.amp(0., gate)),
                    gain: Ramp::new(f64::NAN),
                    end: p.env.end(gate) * spec.ts,
                })
                .collect(),
            chain: fxs(&lay.chain, lay.ch),
            ear: Ear::new(
                &spec.place,
                scene,
                &lay.space,
                lay.follow.as_ref(),
                lay.ch,
                sr,
            ),
            sig: spec.sig,
            sm: vec![f64::NAN; lay.slots],
            lay,
            spec,
            vi,
            pos: 0,
            k: 0,
            g: Ramp::new(f64::NAN),
            pan: [Ramp::new(f64::NAN); 2],
            width: 1.,
            blk: 0.,
            peak: 0.,
            done: false,
        }
    }

    /// Start of a control block: stop when over, else retarget every parameter.
    fn control(&mut self, sr: f64) {
        let (lay, spec) = (self.lay, self.spec);
        let t = self.pos as f64 / sr;
        if self.k > 0
            && self.blk < QUIET
            && !self.ear.in_flight()
            && self.parts.iter().all(|p| p.over(t))
        {
            self.done = true;
            return;
        }
        self.blk = 0.;
        self.ear.block(self.k, &mut self.sig);
        let lt = (self.pos + CTL) as f64 / sr;
        self.sig[Signal::T as usize] = Some(spec.t_on + lt);
        let mut e = Ev {
            t: if spec.triggered { lt / spec.ts } else { lt },
            sig: &self.sig,
            sm: &mut self.sm,
            pitch: spec.pf,
            hz_max: MAX_HZ_FRAC * sr,
        };
        e.pitch = spec.pf * 2f64.powf(lay.pitch_st.v(&mut e) / 12.);
        let (et, gate) = (lt / spec.ts, spec.gate / spec.ts);
        for p in &mut self.parts {
            p.control(&mut e, et, gate, sr);
        }
        for f in &mut self.chain {
            f.control(&mut e, sr);
        }
        let vel = match &lay.velocity {
            Some(v) => v.v(&mut e),
            None => spec.vel,
        };
        self.g.to(vel * from_db(lay.gain_db.v(&mut e)) * spec.gain);
        let p = (lay.pan.v(&mut e) + self.ear.pan).clamp(-1., 1.);
        self.width = lay.width.v(&mut e);
        let th = (p + 1.) * PI / 4.;
        // a stereo layer balances its channels: unity at the centre
        let k = if lay.ch == 2 { SQRT_2 } else { 1. };
        self.pan[0].to(k * th.cos());
        self.pan[1].to(k * th.sin());
        self.k += 1;
    }

    /// Adds the voice into `out` (direct) and `send` (reverb tap) from its current sample on.
    fn run(
        &mut self,
        out: &mut [[f64; 2]],
        send: &mut [f64],
        sr: f64,
        occlusion: &mut bind::OcclusionMeter,
    ) {
        let ch = self.lay.ch;
        for (o, s) in out.iter_mut().zip(send.iter_mut()) {
            if self.pos.is_multiple_of(CTL) {
                self.control(sr);
                if self.done {
                    return;
                }
                self.ear.measure(occlusion, self.spec.at + self.pos);
            }
            let mut x = [0.; 2];
            for p in &mut self.parts {
                let y = p.tick();
                x[0] += y[0];
                x[1] += y[1];
            }
            for (c, x) in x.iter_mut().enumerate().take(ch) {
                for f in &mut self.chain {
                    *x = f.tick(*x, c);
                }
            }
            let g = self.g.next();
            let x = [x[0] * g, x[1] * g];
            self.blk = self.blk.max(x[0].abs());
            if ch == 2 {
                self.blk = self.blk.max(x[1].abs());
            }
            let (y, sd) = self.ear.tick(x, ch, self.pos, g);
            let (gl, gr) = (self.pan[0].next(), self.pan[1].next());
            let v = if ch == 1 {
                [y[0] * gl, y[0] * gr]
            } else {
                let (l, r) = (y[0] * gl, y[1] * gr);
                let (m, side) = (0.5 * (l + r), 0.5 * (l - r) * self.width);
                [m + side, m - side]
            };
            self.peak = self.peak.max(v[0].abs()).max(v[1].abs());
            o[0] += v[0];
            o[1] += v[1];
            *s += sd;
            self.pos += 1;
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Pass {
    /// layer levels: no reverb, no limiter
    Levels,
    /// mix loudness for target_lufs: no limiter
    Master,
    Final,
}

/// One layer during a render pass.
struct Lr<'p> {
    dry: Option<Arc<Dry>>,
    synthesized: usize,
    live: Vec<Voice<'p>>,
    occlusion: bind::OcclusionMeter,
    next: usize,
    out: Vec<[f64; 2]>,
    send: Vec<f64>,
    /// ducking detector mean square, gain
    duck: [f64; 2],
    meter: Meter,
    first: Option<usize>,
    last: Option<usize>,
    peaks: Vec<f64>,
}

// Immutable pre-mix layer. Never cache detector, reverb or limiter state across edits.
struct Dry {
    out: Vec<[f64; 2]>,
    send: Vec<f64>,
    peaks: Vec<f64>,
    occlusion: bind::OcclusionMeter,
}

impl<'p> Lr<'p> {
    fn synthesize(&mut self, lay: &'p Layer, scene: &'p Scene, sr: f64, b: usize, len: usize) {
        self.out[..len].fill([0.; 2]);
        self.send[..len].fill(0.);
        while self.next < lay.voices.len() && lay.voices[self.next].at < b + len {
            self.live.push(Voice::new(
                lay,
                &lay.voices[self.next],
                self.next,
                scene,
                sr,
            ));
            self.next += 1;
        }
        for v in &mut self.live {
            let i0 = v.spec.at.saturating_sub(b);
            v.run(
                &mut self.out[i0..len],
                &mut self.send[i0..len],
                sr,
                &mut self.occlusion,
            );
        }
        let peaks = &mut self.peaks;
        self.live.retain(|v| {
            if v.done {
                peaks[v.vi] = v.peak;
            }
            !v.done
        });
    }

    fn prepare(&mut self, p: &'p Plan, lay: &'p Layer, start: usize, end: usize) -> R<()> {
        static CACHE: crate::bake_cache::BakeCache<(String, u32, usize, usize, usize), Dry> =
            crate::bake_cache::BakeCache::new();
        self.dry = None;
        let (dry, hit) = CACHE.get_or_bake(
            (lay.source_key.clone(), p.sr_u, p.n, start, end),
            p.cache_limit,
            || {
                let mut out = Vec::with_capacity(end - start);
                let mut send = Vec::with_capacity(end - start);
                // A hit skips the stateful oscillator and filters. On the next miss
                // catch up from their last live position, never from a reset voice.
                for b in (self.synthesized..end).step_by(BLOCK) {
                    crate::tick()?;
                    let len = BLOCK.min(end - b);
                    self.synthesize(lay, &p.scene, p.sr, b, len);
                    if b >= start {
                        out.extend_from_slice(&self.out[..len]);
                        send.extend_from_slice(&self.send[..len]);
                    }
                }
                self.synthesized = end;
                let mut peaks = vec![];
                if end == p.n {
                    for v in self.live.drain(..) {
                        self.peaks[v.vi] = v.peak;
                    }
                    peaks = std::mem::take(&mut self.peaks);
                }
                Ok(Dry {
                    out,
                    send,
                    peaks,
                    occlusion: self.occlusion.clone(),
                })
            },
            |k, d| {
                k.0.capacity()
                    + (2 * d.out.capacity() + d.send.capacity() + d.peaks.capacity())
                        * size_of::<f64>()
            },
        )?;
        crate::system::cache_event(if hit {
            "sound_layer_hit"
        } else {
            "sound_layer_miss"
        });
        if end == p.n {
            self.live.clear();
            self.peaks.clone_from(&dry.peaks);
            self.occlusion = dry.occlusion.clone();
        }
        self.dry = Some(dry);
        Ok(())
    }
}

/// Master output after the limiter: its latency skipped, metered, as 16-bit bytes.
struct Sink {
    skip: usize,
    meter: Meter,
    bytes: Option<Vec<u8>>,
    gr_min: f64,
    gr_n: usize,
}

impl Sink {
    fn push(&mut self, y: [f64; 2], g: f64) {
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        self.gr_min = self.gr_min.min(g);
        self.gr_n += usize::from(g < GR_COUNT);
        // the meter sees the unclamped mix, so clip_n counts what the WAV clamps
        self.meter.push([y[0] as f32, y[1] as f32]);
        if let Some(b) = &mut self.bytes {
            for v in y {
                b.extend_from_slice(&((v.clamp(-1., 1.) * 32767.).round() as i16).to_le_bytes());
            }
        }
    }
}

struct LayerRun {
    occlusion: bind::OcclusionMeter,
    meter: MeterOut,
    first: Option<usize>,
    last: Option<usize>,
    peaks: Vec<f64>,
}

struct Run {
    total: MeterOut,
    layers: Vec<LayerRun>,
    gr_min: f64,
    gr_n: usize,
}

/// 44-byte header of 16-bit PCM stereo with `n` frames.
fn wav_header(n: usize, sr: u32) -> Vec<u8> {
    let data = (n * 4) as u32;
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + data).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&sr.to_le_bytes());
    h.extend_from_slice(&(sr * 4).to_le_bytes());
    h.extend_from_slice(&4u16.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data.to_le_bytes());
    h
}

/// One pass over the timeline in BLOCK frames: voices -> layer (duck, level, meter) -> bus ->
/// sends -> reverbs -> master gain -> limiter -> meter -> WAV.
fn render(
    p: &Plan,
    gains: &[f64],
    master: f64,
    pass: Pass,
    mut wav: Option<&mut Output>,
) -> R<Run> {
    let sr = p.sr;
    let mc = &p.meter;
    let hop = if pass == Pass::Final {
        mc.hop_s
    } else {
        p.n as f64 / sr
    };
    let mk = || Meter::new(p.sr_u, hop, &mc.bands, mc.silence_db, mc.silence_min_s);
    let mut ls: Vec<Lr> = p
        .layers
        .iter()
        .map(|l| Lr {
            dry: None,
            synthesized: 0,
            live: vec![],
            occlusion: Default::default(),
            next: 0,
            out: vec![[0.; 2]; BLOCK],
            send: vec![0.; BLOCK],
            duck: [0., 1.],
            meter: mk(),
            first: None,
            last: None,
            peaks: vec![0.; l.voices.len()],
        })
        .collect();
    // All layers share the available working space. Pin only the current
    // block-aligned range, so a long layer can be reused across passes.
    let frames =
        p.cache_limit.min(crate::system::mem_budget_bytes()) / ls.len() / (3 * size_of::<f64>());
    let chunk = if frames >= p.n {
        p.n
    } else {
        frames / BLOCK * BLOCK
    };
    let mut revs: Vec<dsp::Fdn> = if pass == Pass::Levels {
        vec![]
    } else {
        p.reverbs
            .iter()
            .map(|r| dsp::Fdn::new(sr, r.size, r.rt60, r.damp_hz, r.predelay, C_MPS))
            .collect()
    };
    let mut lim = match (pass, p.limiter) {
        (Pass::Final, Some([ceil, look, rel])) => Some((
            dsp::Limiter::new(sr, ceil, look, rel),
            (look * sr).round() as usize,
        )),
        _ => None,
    };
    let mut sink = Sink {
        skip: lim.as_ref().map_or(0, |l| l.1),
        meter: mk(),
        bytes: wav.is_some().then(Vec::new),
        gr_min: 1.,
        gr_n: 0,
    };
    if let Some(o) = &mut wav {
        o.file.write_all(&wav_header(p.n, p.sr_u))?;
    }
    let thr = from_db(mc.silence_db);
    let a_rms = 1. - (-1. / (DUCK_RMS_S * sr)).exp();
    let mut det = vec![0.; BLOCK];
    let mut b = 0;
    while b < p.n {
        crate::tick()?;
        let len = BLOCK.min(p.n - b);
        for &li in &p.order {
            let lay = &p.layers[li];
            // the detector reads layers already rendered this block (duck order)
            if let Some(d) = &lay.duck {
                for (i, x) in det[..len].iter_mut().enumerate() {
                    *x =
                        d.by.iter()
                            .map(|&k| 0.5 * (ls[k].out[i][0] + ls[k].out[i][1]))
                            .sum();
                }
            }
            let l = &mut ls[li];
            if chunk > 0 {
                let offset = b % chunk;
                if offset == 0 {
                    l.prepare(p, lay, b, b.saturating_add(chunk).min(p.n))?;
                }
                let dry = l.dry.as_ref().unwrap();
                l.out[..len].copy_from_slice(&dry.out[offset..offset + len]);
                l.send[..len].copy_from_slice(&dry.send[offset..offset + len]);
            } else {
                l.synthesize(lay, &p.scene, sr, b, len);
            }
            for i in 0..len {
                let mut k = gains[li];
                if let Some(d) = &lay.duck {
                    let [ms, g] = &mut l.duck;
                    *ms += (det[i] * det[i] - *ms) * a_rms;
                    let target = if *ms > d.thr2 { d.floor } else { 1. };
                    *g = target + (*g - target) * if target < *g { d.att } else { d.rel };
                    k *= *g;
                }
                let o = &mut l.out[i];
                *o = [o[0] * k, o[1] * k];
                l.send[i] *= k;
                l.meter.push([o[0] as f32, o[1] as f32]);
                if o[0].abs().max(o[1].abs()) >= thr {
                    l.first.get_or_insert(b + i);
                    l.last = Some(b + i);
                }
            }
        }
        for i in 0..len {
            let mut x = [0.; 2];
            for l in &ls {
                x[0] += l.out[i][0];
                x[1] += l.out[i][1];
            }
            for (r, f) in p.reverbs.iter().zip(&mut revs) {
                let y = f.tick(r.from.iter().map(|&(li, lv)| ls[li].send[i] * lv).sum());
                let (m, s) = (0.5 * (y[0] + y[1]), 0.5 * (y[0] - y[1]) * r.width);
                x[0] += (m + s) * r.ret;
                x[1] += (m - s) * r.ret;
            }
            let x = [x[0] * master, x[1] * master];
            let (y, g) = match &mut lim {
                Some((l, _)) => l.tick(x),
                None => (x, 1.),
            };
            sink.push(y, g);
        }
        if let (Some(o), Some(bytes)) = (&mut wav, &mut sink.bytes) {
            o.file.write_all(bytes)?;
            bytes.clear();
        }
        b += len;
    }
    if let Some((l, lat)) = &mut lim {
        for _ in 0..*lat {
            let (y, g) = l.tick([0.; 2]);
            sink.push(y, g);
        }
    }
    if let (Some(o), Some(bytes)) = (&mut wav, &mut sink.bytes) {
        o.file.write_all(bytes)?;
    }
    for l in &mut ls {
        for v in &l.live {
            l.peaks[v.vi] = v.peak;
        }
    }
    Ok(Run {
        total: sink.meter.finish(),
        layers: ls
            .into_iter()
            .map(|l| LayerRun {
                occlusion: l.occlusion,
                meter: l.meter.finish(),
                first: l.first,
                last: l.last,
                peaks: l.peaks,
            })
            .collect(),
        gr_min: sink.gr_min,
        gr_n: sink.gr_n,
    })
}

/// `OpDef::pre_run_check`: every reject before the job runs; a batch `@step` value is checked when
/// its step runs.
pub(crate) fn check(j: &J) -> R<()> {
    if crate::batch::dependencies(j).is_empty() {
        plan(j).map(drop)
    } else {
        Ok(())
    }
}

/// `sound`: render the layers, measure, write the WAV (not on a dry run).
pub fn execute(j: &J) -> R<J> {
    let mut p = plan(j)?;
    let mut out = p
        .output
        .as_deref()
        .map(|o| Output::new(Path::new(o)))
        .transpose()?;
    let mut gains = vec![1.; p.layers.len()];
    if p.layers.iter().any(|l| l.level.is_some()) {
        let run = render(&p, &gains, 1., Pass::Levels, None)?;
        for (i, (l, r)) in p.layers.iter().zip(&run.layers).enumerate() {
            let (got, target) = match l.level {
                Some(Level::Lufs(t)) => (r.meter.lufs_i, t),
                Some(Level::Peak(t)) => (r.meter.peak_db, t),
                None => continue,
            };
            // shortcut: ducking in pass 1 hears the `by` layers before their own level gain
            if let Some(got) = got.filter(|&g| g > ABS_GATE) {
                gains[i] = from_db(target - got);
            } else {
                p.notes.add(
                    &format!("layers[{i}].level"),
                    J::Num(target),
                    J::Num(0.),
                    "silent_layer",
                );
            }
        }
    }
    let mut master = from_db(p.gain_db);
    let mut applied = None;
    if let Some(t) = p.target_lufs {
        let m = render(&p, &gains, master, Pass::Master, None)?.total.lufs_i;
        if let Some(m) = m.filter(|&m| m > ABS_GATE) {
            applied = Some(t - m);
            master *= from_db(t - m);
        } else {
            p.notes
                .add("master.target_lufs", J::Num(t), J::Null, "silent_mix");
        }
    }
    let run = render(&p, &gains, master, Pass::Final, out.as_mut())?;
    if let Some(o) = out {
        o.finish()?;
    }
    for (f, got, used, why) in std::mem::take(&mut p.notes.0) {
        crate::system::adjusted(&f, got, used, why);
    }
    Ok(result(&p, run, &gains, applied))
}

/// `result_sound`.
fn result(p: &Plan, run: Run, gains: &[f64], applied: Option<f64>) -> J {
    let mut res = run.total.json();
    res["total"]["gr_max_db"] = J::Num(round1(-20. * run.gr_min.log10()));
    res["total"]["gr_s"] = J::Num(round2(run.gr_n as f64 / p.sr));
    if let Some(g) = applied {
        res["total"]["gain_applied_db"] = J::Num(round1(g));
    }
    if let Some(o) = &p.output {
        res["output"] = st(o);
    }
    res["sr"] = num(p.sr_u as usize);
    res["duration_s"] = J::Num(round2(p.n as f64 / p.sr));
    let s = |i: Option<usize>| i.map_or(J::Null, |i| J::Num(round2(i as f64 / p.sr)));
    let db = |x: f64| J::Num(round1(x));
    let odb = |x: Option<f64>| x.map_or(J::Null, db);
    res["layer_cols"] = arr(LAYER_COLS.map(st));
    if p.layers.iter().any(|l| l.space.has_occluders()) {
        res["occlusion"] = obj([
            ("method", st("segment_open_aabb")),
            ("block_samples", num(CTL)),
            (
                "cols",
                arr([
                    "layer",
                    "tested_blocks",
                    "blocked_blocks",
                    "missing_blocks",
                    "first_blocked_sample",
                    "last_blocked_sample",
                    "max_boxes",
                    "max_loss_db",
                    "min_lowpass_hz",
                ]
                .map(st)),
            ),
            (
                "rows",
                arr(p
                    .layers
                    .iter()
                    .zip(&run.layers)
                    .filter(|(l, _)| l.space.has_occluders())
                    .map(|(l, r)| r.occlusion.row(&l.id))),
            ),
        ]);
    }
    res["layers"] = arr(p
        .layers
        .iter()
        .zip(&run.layers)
        .zip(gains)
        .map(|((l, r), g)| {
            let mut d = [f64::INFINITY, f64::NEG_INFINITY];
            for v in &l.voices {
                if let Place::Fixed(f) = &v.place {
                    d = [d[0].min(f.tau), d[1].max(f.tau)];
                }
            }
            if let Some(f) = &l.follow {
                d = [d[0].min(f.range[0]), d[1].max(f.range[1])];
            }
            arr([
                st(&l.id),
                num(l.voices.len()),
                odb(r.meter.peak_db),
                odb(r.meter.lufs_i),
                odb(r.meter.lufs_max_m),
                r.meter.centroid_hz.map_or(J::Null, |c| J::Num(c.round())),
                s(r.first),
                s(r.last),
                db(20. * g.log10()),
                if d[0].is_finite() {
                    nums(d.map(round2))
                } else {
                    J::Null
                },
            ])
        }));
    if p.meter.per_layer {
        if let J::Arr(cols) = &mut res["meter_cols"] {
            cols.extend(p.layers.iter().map(|l| st(&format!("lufs_m.{}", l.id))));
        }
        if let J::Arr(rows) = &mut res["meter"] {
            for (k, row) in rows.iter_mut().enumerate() {
                if let J::Arr(row) = row {
                    row.extend(
                        run.layers
                            .iter()
                            .map(|r| r.meter.rows.get(k).map_or(J::Null, |x| odb(x[1]))),
                    );
                }
            }
        }
    }
    let mut ev = vec![];
    for (l, r) in p.layers.iter().zip(&run.layers) {
        for (v, &pk) in l.voices.iter().zip(&r.peaks).filter(|(v, _)| v.triggered) {
            ev.push((&l.id, v, pk));
        }
    }
    if !ev.is_empty() {
        ev.sort_by(|a, b| a.1.t_on.total_cmp(&b.1.t_on));
        let omitted = ev.len().saturating_sub(p.meter.max_rows);
        res["event_cols"] = arr(EVENT_COLS.map(st));
        res["events"] = arr(ev.into_iter().take(p.meter.max_rows).map(|(id, v, pk)| {
            let dist = match &v.place {
                Place::Fixed(f) => J::Num(round1(f.dist)),
                _ => J::Null,
            };
            arr([
                st(id),
                J::Num(round2(v.t_on)),
                st(&v.src),
                J::Num(round2(v.vel)),
                dist,
                if pk > 0. {
                    db(20. * pk.log10())
                } else {
                    J::Null
                },
            ])
        }));
        if omitted > 0 {
            res["events_omitted"] = num(omitted);
        }
    }
    if !p.modal.is_empty() {
        res["modal"] = arr(p.modal.iter().cloned());
    }
    let mut br: Vec<f64> = p
        .layers
        .iter()
        .flat_map(|l| l.follow.iter())
        .flat_map(|f| f.breaks_s(p.sr))
        .map(round2)
        .collect();
    br.sort_by(f64::total_cmp);
    br.dedup();
    if !br.is_empty() {
        res["breaks_s"] = nums(br);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_layers_match_streaming_and_recheck_event_files() -> R<()> {
        let file =
            std::env::temp_dir().join(format!("ff-sound-events-{}.json", std::process::id()));
        let mut j = parse(
            br#"{"dry_run":true,"duration_s":0.25,"sample_rate":16000,
            "layers":[{"id":"lead","source":{"osc":"sine","hz":440},"on":{"match":"cue"}},
                      {"id":"bed","source":{"osc":"sine","hz":120}}]}"#,
        )?;
        j["shots"] = arr([obj([("events", st(file.to_str().unwrap()))])]);
        let write = |time| {
            std::fs::write(
                &file,
                arr([obj([("event", st("cue")), ("t_s", J::Num(time))])]).dump(),
            )
        };
        write(0.05)?;
        let mut original = plan(&j)?;
        write(0.15)?;
        let changed = plan(&j)?;
        std::fs::remove_file(file)?;
        assert_ne!(original.layers[0].source_key, changed.layers[0].source_key);
        assert_eq!(original.layers[1].source_key, changed.layers[1].source_key);
        let mix = |p: &Plan| -> R<J> {
            let gains = [1., 0.5];
            Ok(result(
                p,
                render(p, &gains, 1., Pass::Final, None)?,
                &gains,
                None,
            ))
        };
        original.cache_limit = 0;
        let reference = mix(&original)?;
        // One block per layer, including a short final block. The first pass
        // bakes, the second reuses, then a different block size must still agree.
        original.cache_limit = 2 * BLOCK * 3 * size_of::<f64>();
        assert_eq!(reference, mix(&original)?);
        assert_eq!(reference, mix(&original)?);
        original.cache_limit = 1 << 20;
        assert_eq!(reference, mix(&original)?);
        assert_eq!(reference, mix(&original)?);
        assert_ne!(reference, mix(&changed)?);
        Ok(())
    }

    /// `[[t, 0..1]]` reads as amplitude to everyone and plays flat, because the keys are dB.
    #[test]
    fn envelope_keys_that_look_like_amplitudes_are_reported() -> R<()> {
        let notes = |env: &str| -> R<Vec<(String, J, J, &'static str)>> {
            let job = format!(
                r#"{{"dry_run":true,"duration_s":1,"layers":[{{"id":"a","source":{{"noise":"pink"}},"env":{env}}}]}}"#
            );
            Ok(plan(&parse(job.as_bytes())?)?.notes.0)
        };
        let found = notes("[[0,0],[0.5,1],[1,0.5]]")?;
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0.as_str(), found[0].3),
            ("layers.0.env", "keys_are_db")
        );
        assert!(found[0].2.dump().contains("[[0,-60],[0.5,0],[1,-6]]"));
        for right in ["[[0,-60],[0.5,0],[1,-60]]", "[[0,0],[1,0]]", r#"{"a":0.1}"#] {
            assert!(notes(right)?.is_empty(), "{right}");
        }
        Ok(())
    }

    #[test]
    fn report_all_in_range_voices_unless_explicitly_limited() -> R<()> {
        let mut layer =
            parse(br#"{"id":"taps","source":{"osc":"sine","hz":500},"length_s":0.001}"#)?;
        layer["at_s"] = arr((0..66).map(|i| J::Num(i as f64 / 100.)));
        let mut j = obj([
            ("dry_run", J::Bool(true)),
            ("duration_s", J::Num(0.65)),
            ("sample_rate", num(16000)),
            ("layers", arr([layer])),
        ]);
        let p = plan(&j)?;
        assert!(p.notes.0.iter().any(|n| n.3 == "after_timeline_end"));
        let mix = |p: &Plan| -> R<J> {
            Ok(result(
                p,
                render(p, &[1.], 1., Pass::Final, None)?,
                &[1.],
                None,
            ))
        };
        assert_eq!(mix(&p)?["events"].items()?.len(), 65);
        j["meter"] = obj([("max_event_rows", num(5))]);
        assert_eq!(mix(&plan(&j)?)?["events_omitted"], num(60));
        Ok(())
    }

    #[test]
    fn direct_occlusion_respects_segment_bounds_and_filters_the_rendered_signal() -> R<()> {
        let sine = |boxes: &str| -> R<J> {
            execute(&parse(
                format!(
                    r#"{{"op":"sound","dry_run":true,"duration_s":0.5,"sample_rate":48000,
                "layers":[{{"id":"probe","gain_db":-20,"source":{{"osc":"sine","hz":5000}},
                "space":{{"distance_m":4,"air_k":0,"rolloff":0,"delay":"none"{boxes}}}}}]}}"#
                )
                .as_bytes(),
            )?)
        };
        let many = [r#"{"min":[-1,-1,1],"max":[1,1,2],"loss_db":0}"#; 65].join(",");
        let dense = sine(&format!(r#","occluders":[{many}]"#))?;
        assert_eq!(dense["occlusion"]["rows"].items()?[0].items()?[6], num(65));
        let base = sine("")?;
        assert_eq!(base["occlusion"], J::Null);
        let clear = sine(
            r#","occluders":[{"min":[0,-1,1],"max":[1,1,3]},{"min":[-1,-1,4],"max":[1,1,5]}]"#,
        )?;
        assert_eq!(base["total"], clear["total"]);
        assert_eq!(clear["occlusion"]["rows"].items()?[0].items()?[2], num(0));
        let muted =
            sine(r#","occluders":[{"min":[-1,-1,1],"max":[1,1,2],"loss_db":12,"lowpass_hz":0}]"#)?;
        let rms = |r: &J| r["total"]["rms_db"].f().unwrap();
        assert!((rms(&base) - rms(&muted) - 12.).abs() < 0.2);
        let filtered = sine(
            r#","occluders":[{"min":[-1,-1,1],"max":[1,1,2],"loss_db":5},{"min":[-1,-1,2],"max":[1,1,3],"loss_db":7,"lowpass_hz":500}]"#,
        )?;
        assert!(rms(&filtered) < rms(&muted) - 18.);
        let row = filtered["occlusion"]["rows"].items()?[0].items()?;
        assert_eq!(row[1], num(750));
        assert_eq!(row[1], row[2]);
        assert_eq!(row[4], num(0));
        assert_eq!(row[5], num(24000 - CTL));
        assert_eq!(&row[6..], &[num(2), num(12), num(500)]);
        assert!(sine(r#","occluders":[{"min":[1,0,0],"max":[0,1,1]}]"#).is_err());
        assert!(
            sine(r#","occluders":[{"min":[0,0,0],"max":[1,1,1],"lowpass_hz":25000}]"#).is_err()
        );
        Ok(())
    }

    #[test]
    fn followed_source_crosses_world_box_only_during_part_of_the_shot() -> R<()> {
        let j = parse(br#"{"op":"sound","dry_run":true,"duration_s":1,"sample_rate":16000,
            "shots":[{"trajectory":{"fps":1,"frames":[
                {"camera":{"pos":[10,0,0],"target":[10,0,1]},"actors":{"test":{"pos":[6,0,4]}}},
                {"camera":{"pos":[10,0,0],"target":[10,0,1]},"actors":{"test":{"pos":[14,0,4]}}}]}}],
            "layers":[{"id":"signal","follow":"test","source":{"osc":"sine","hz":440},
                "space":{"occluders":[{"min":[9.5,-1,1.5],"max":[10.5,1,2.5]}]}}]}"#)?;
        let report = execute(&j)?;
        let row = report["occlusion"]["rows"].items()?[0].items()?;
        assert_eq!(row[1], num(500));
        assert!(row[2].u()? > 0 && row[2].u()? < row[1].u()?);
        assert_eq!(row[3], num(0));
        assert!(row[4].u()? > 0 && row[4].u()? < 8000 && row[5].u()? > 8000 && row[5].u()? < 15968);
        Ok(())
    }

    #[test]
    fn a_source_343_m_away_starts_one_second_late() -> R<()> {
        let r = execute(&parse(
            br#"{"op":"sound","dry_run":true,"duration_s":2,"layers":[{"id":"a","source":{"osc":"sine","hz":440},"env":{"a":0},"space":{"distance_m":343,"air_k":0}}]}"#,
        )?)?;
        let row = r["layers"].items()?[0].items()?;
        assert_eq!(row[6], J::Num(1.), "{}", r.dump());
        assert_eq!(row[9], nums([1., 1.]));
        Ok(())
    }

    #[test]
    #[ignore = "timing: cargo test --release sound::tests -- --ignored --nocapture"]
    fn sixty_seconds_of_eight_layers_against_real_time() -> R<()> {
        let j = parse(
            br#"{"op":"sound","dry_run":true,"duration_s":60,"reverbs":{"hall":{"size_m":20}},"layers":[
              {"id":"wind","preset":"wind","sends":{"hall":0.3}},
              {"id":"rain","preset":"rain","gain_db":-12},
              {"id":"fire","preset":"fire","space":{"distance_m":6,"azimuth_deg":-30}},
              {"id":"hits","preset":"impact","at_s":[1,5,9,13,17,21,25,29,33,37,41,45,49,53,57],"sends":{"hall":0.5}},
              {"id":"steps","preset":"footstep","at_s":[0.5,1,1.5,2,2.5,3,3.5,4,4.5,5,5.5,6]},
              {"id":"roar","preset":"voice_roar","at_s":[10,30,50],"space":{"distance_m":800},"sends":{"hall":1}},
              {"id":"pad","preset":"pad","duck":{"by":["roar"]}},
              {"id":"drone","preset":"drone","gain_db":-6}]}"#,
        )?;
        let t = std::time::Instant::now();
        let r = execute(&j)?;
        let s = t.elapsed().as_secs_f64();
        eprintln!(
            "sound: 60 s in {s:.2} s = {:.0}x real time; total {}",
            60. / s,
            r["total"].dump()
        );
        assert_eq!(r["layers"].items()?.len(), 8);
        Ok(())
    }
}
