//! DSP blocks of the `sound` op. State is f64; units are Hz, s, dB, m, m/s unless a name says otherwise.
//! Every block is allocation-free per sample; preconditions the engine guarantees are on each item.
use std::collections::VecDeque;
use std::f64::consts::{FRAC_1_SQRT_2, LN_10, PI, TAU};
use std::sync::OnceLock;

/// Feedback states below this magnitude (-600 dB) flush to 0, so decays never reach subnormal floats.
const TINY: f64 = 1e-30;
/// ln(1000): a decay of 60 dB in nepers.
const LN_1000: f64 = 3. * LN_10;
/// Highest filter centre as a fraction of the sample rate (spec 2.3); formant bands at or above it are muted.
pub(crate) const MAX_HZ_FRAC: f64 = 0.49;
const FRAC_1_SQRT_8: f64 = FRAC_1_SQRT_2 / 2.;
/// One u32 phase cycle (2^32) as f64.
const CYCLE: f64 = 4_294_967_296.;

fn ftz(x: f64) -> f64 {
    if x.abs() < TINY { 0. } else { x }
}

fn wrap(x: f64) -> f64 {
    x - x.floor()
}

fn next(i: usize, len: usize) -> usize {
    if i + 1 == len { 0 } else { i + 1 }
}

// ---------------------------------------------------------------- oscillators

const SINE_BITS: u32 = 12;
const SINE_N: usize = 1 << SINE_BITS;
static SINE: OnceLock<[f64; SINE_N]> = OnceLock::new();

/// Oscillator waveform; `Pulse(duty)` with duty in [0, 1] is high for the first `duty` of each cycle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Wave {
    Sine,
    Saw,
    Square,
    Triangle,
    Pulse(f64),
}

/// Phase-accumulator oscillator; one cycle = 2^32 phase units.
#[derive(Clone)]
pub(crate) struct Osc {
    phase: u32,
    table: &'static [f64; SINE_N],
}

impl Osc {
    /// `seed` is the start phase in 1/2^32 cycles (0: sine starts at 0, rising).
    pub(crate) fn new(seed: u32) -> Self {
        let table =
            SINE.get_or_init(|| std::array::from_fn(|i| (TAU * i as f64 / SINE_N as f64).sin()));
        Self { phase: seed, table }
    }

    /// One sample; `inc` = hz/sr*2^32, `pm` = phase offset in radians (FM). Pulse and square are zero-mean.
    pub(crate) fn tick(&mut self, w: Wave, inc: u32, pm: f64) -> f64 {
        let p = self.phase.wrapping_add((pm * (CYCLE / TAU)) as i64 as u32);
        self.phase = self.phase.wrapping_add(inc);
        let (t, dt) = (p as f64 / CYCLE, inc as f64 / CYCLE);
        match w {
            Wave::Sine => {
                let i = (p >> (32 - SINE_BITS)) as usize;
                let d = (p & ((1 << (32 - SINE_BITS)) - 1)) as f64 * (TAU / CYCLE);
                let (s, c) = (self.table[i], self.table[(i + SINE_N / 4) & (SINE_N - 1)]);
                // sin(a + d) to second order in d: error <= d^3/6 < 1e-9 for d < 2pi/4096.
                s + d * (c - 0.5 * d * s)
            }
            Wave::Saw => 2. * t - 1. - blep(t, dt),
            Wave::Square => pulse(t, dt, 0.5),
            Wave::Pulse(duty) => pulse(t, dt, duty),
            // shortcut: naive triangle aliases for fundamentals above ~4 kHz; add a BLAMP if bright triangles matter.
            Wave::Triangle => 1. - 4. * (wrap(t + 0.25) - 0.5).abs(),
        }
    }
}

/// Two-sample polynomial band-limited step residual (Valimaki 2007) at phase `t` in [0, 1), step `dt`.
fn blep(t: f64, dt: f64) -> f64 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.
    } else if t > 1. - dt {
        let x = (t - 1.) / dt;
        x * x + x + x + 1.
    } else {
        0.
    }
}

/// Band-limited pulse, +1 for t < duty and -1 after, shifted to zero mean.
fn pulse(t: f64, dt: f64, duty: f64) -> f64 {
    let naive = if t < duty { 1. } else { -1. };
    naive + blep(t, dt) - blep(wrap(t + 1. - duty), dt) - (2. * duty - 1.)
}

// ---------------------------------------------------------------- noise

/// Kellet "economy" pink filter, pole per section (from memory; test pink_and_brown_slopes checks the slope).
const PINK_POLE: [f64; 3] = [0.99765, 0.96300, 0.57000];
/// Kellet economy section input gains (from memory; test pink_and_brown_slopes checks the slope).
const PINK_GAIN: [f64; 3] = [0.0990460, 0.2965164, 1.0526913];
/// Kellet economy direct white term (from memory; test pink_and_brown_slopes checks the slope).
const PINK_DIRECT: f64 = 0.1848;
/// 1/sqrt(sum of squared impulse response) of the filter above, so pink RMS = white RMS.
const PINK_NORM: f64 = 0.335_681_496;
/// Brown leak per sample (from memory; test pink_and_brown_slopes checks the slope).
const BROWN_LEAK: f64 = 0.998;
/// Brown input gain, ~sqrt(1 - leak^2) so brown RMS = white RMS.
const BROWN_GAIN: f64 = 0.0632;

/// murmur3 finalizer: decorrelates neighbouring seeds.
fn fmix32(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

/// Spectral color for noise and dust sources.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Color {
    White,
    Pink,
    Brown,
}

/// xorshift32 noise source with pink and brown filters; same seed, same sequence.
#[derive(Clone)]
pub(crate) struct Noise {
    s: u32,
    pink: [f64; 3],
    brown: f64,
}

impl Noise {
    pub(crate) fn new(seed: u32) -> Self {
        let s = fmix32(seed);
        Self {
            s: if s == 0 { 0x9e37_79b9 } else { s },
            pink: [0.; 3],
            brown: 0.,
        }
    }

    fn bits(&mut self) -> u32 {
        let mut x = self.s;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.s = x;
        x
    }

    /// Uniform in [-1, 1).
    pub(crate) fn white(&mut self) -> f64 {
        self.bits() as i32 as f64 / 2_147_483_648.
    }

    /// Uniform in (0, 1) (never 0).
    pub(crate) fn unit(&mut self) -> f64 {
        self.bits() as f64 / CYCLE
    }

    /// Applies the Kellet economy -3 dB/octave pink filter to one sample.
    pub(crate) fn filter_pink(&mut self, x: f64) -> f64 {
        for ((b, a), g) in self.pink.iter_mut().zip(PINK_POLE).zip(PINK_GAIN) {
            *b = ftz(a * *b + g * x);
        }
        (self.pink.iter().sum::<f64>() + PINK_DIRECT * x) * PINK_NORM
    }

    /// Applies the leaky -6 dB/octave brown integrator to one sample.
    pub(crate) fn filter_brown(&mut self, x: f64) -> f64 {
        self.brown = ftz(BROWN_LEAK * self.brown + BROWN_GAIN * x);
        self.brown
    }

    /// -3 dB/octave noise (flat below ~20 Hz at 48 kHz), RMS = white's.
    pub(crate) fn pink(&mut self) -> f64 {
        let w = self.white();
        self.filter_pink(w)
    }

    /// -6 dB/octave noise (flat below ~15 Hz at 48 kHz), RMS = white's.
    pub(crate) fn brown(&mut self) -> f64 {
        let w = self.white();
        self.filter_brown(w)
    }
}

/// Random impulses, amplitude +-U(0.5, 1), each decaying through a one-pole.
#[derive(Clone)]
pub(crate) struct Dust {
    noise: Noise,
    y: f64,
}

impl Dust {
    pub(crate) fn new(seed: u32) -> Self {
        Self {
            noise: Noise::new(seed),
            y: 0.,
        }
    }

    /// `p` = impulse probability per sample (density_hz/sr); `decay` = per-sample factor in [0, 1), exp(-1/(decay_s*sr)).
    pub(crate) fn tick(&mut self, p: f64, decay: f64) -> f64 {
        let hit = if self.noise.unit() < p {
            let v = self.noise.white();
            v.signum() * (0.5 + 0.5 * v.abs())
        } else {
            0.
        };
        self.y = ftz(decay * self.y + hit);
        self.y
    }

    /// Colored variant of [`Self::tick`]; `Color::White` returns the exact uncolored sample.
    pub(crate) fn tick_colored(&mut self, p: f64, decay: f64, color: Color) -> f64 {
        let x = self.tick(p, decay);
        match color {
            Color::White => x,
            Color::Pink => self.noise.filter_pink(x),
            Color::Brown => self.noise.filter_brown(x),
        }
    }
}

// ---------------------------------------------------------------- filters

/// `Svf` output: `Bp` is 0 dB at hz; `Peak(db)` adds db at hz with the bandwidth of q.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SvfMode {
    Lp,
    Hp,
    Bp,
    Notch,
    Peak(f64),
}

/// TPT state-variable filter (Zavalishin, Simper); precondition 0 <= hz < sr/2 and q > 0.
#[derive(Clone, Default)]
pub(crate) struct Svf {
    k: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    ic1: f64,
    ic2: f64,
    peak_db: f64,
    peak_gain: f64,
}

impl Svf {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Coefficients only; the state is kept, so per-block retuning does not click.
    pub(crate) fn set(&mut self, hz: f64, q: f64, sr: f64) {
        let g = (PI * hz / sr).tan();
        self.k = 1. / q;
        self.a1 = 1. / (1. + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    pub(crate) fn tick(&mut self, x: f64, m: SvfMode) -> f64 {
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = ftz(2. * v1 - self.ic1);
        self.ic2 = ftz(2. * v2 - self.ic2);
        match m {
            SvfMode::Lp => v2,
            SvfMode::Hp => x - self.k * v1 - v2,
            SvfMode::Bp => self.k * v1,
            SvfMode::Notch => x - self.k * v1,
            SvfMode::Peak(db) => {
                // powf per sample is costly; recomputed only when db changes.
                if db != self.peak_db {
                    self.peak_db = db;
                    self.peak_gain = 10f64.powf(db / 20.) - 1.;
                }
                x + self.peak_gain * self.k * v1
            }
        }
    }
}

/// One-pole TPT filter (`OnePole::default()` passes nothing until `set`); precondition 0 <= hz < sr/2.
#[derive(Clone, Default)]
pub(crate) struct OnePole {
    g: f64,
    s: f64,
}

impl OnePole {
    pub(crate) fn set(&mut self, hz: f64, sr: f64) {
        let t = (PI * hz / sr).tan();
        self.g = t / (1. + t);
    }

    pub(crate) fn lp(&mut self, x: f64) -> f64 {
        let v = (x - self.s) * self.g;
        let y = v + self.s;
        self.s = ftz(y + v);
        y
    }

    pub(crate) fn hp(&mut self, x: f64) -> f64 {
        x - self.lp(x)
    }
}

// ---------------------------------------------------------------- delays

/// Ring buffer with fractional read; precondition 0 <= delay_samples <= max (outside, the read clamps to that range).
#[derive(Clone)]
pub(crate) struct DelayLine {
    buf: Vec<f64>,
    w: usize,
}

impl DelayLine {
    pub(crate) fn new(max: usize) -> Self {
        Self {
            buf: vec![0.; max + 3],
            w: 0,
        }
    }

    pub(crate) fn push(&mut self, x: f64) {
        self.buf[self.w] = ftz(x);
        self.w = next(self.w, self.buf.len());
    }

    /// The sample pushed `back` pushes ago (0 = latest); back < buf.len().
    fn back(&self, back: usize) -> f64 {
        let len = self.buf.len();
        let j = self.w + len - 1 - back;
        self.buf[if j >= len { j - len } else { j }]
    }

    /// Value `delay_samples` before the latest push, 4-point cubic Hermite; below 1 sample the newer neighbour is the latest sample.
    pub(crate) fn read(&self, delay_samples: f64) -> f64 {
        let f = wrap(delay_samples);
        let i = (delay_samples.floor().max(0.) as usize).min(self.buf.len() - 3);
        let x0 = self.back(i);
        let xm1 = if i == 0 { x0 } else { self.back(i - 1) };
        let (x1, x2) = (self.back(i + 1), self.back(i + 2));
        let c1 = 0.5 * (x1 - xm1);
        let c2 = xm1 - 2.5 * x0 + 2. * x1 - 0.5 * x2;
        let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
        ((c3 * f + c2) * f + c1) * f + x0
    }
}

/// Fixed delay loop with a one-pole low-pass on its output (`damp` = pole in [0, 1), 0 = none); 0 samples act as 1.
#[derive(Clone)]
struct Loop {
    buf: Vec<f64>,
    i: usize,
    damp: f64,
    lp: f64,
}

impl Loop {
    fn new(delay_samples: usize, damp: f64) -> Self {
        Self {
            buf: vec![0.; delay_samples.max(1)],
            i: 0,
            damp,
            lp: 0.,
        }
    }

    /// The sample written `delay_samples` ago, through the low-pass.
    fn out(&mut self) -> f64 {
        let d = self.buf[self.i];
        self.lp = ftz(d + (self.lp - d) * self.damp);
        self.lp
    }

    fn put(&mut self, v: f64) {
        self.buf[self.i] = v;
        self.i = next(self.i, self.buf.len());
    }
}

/// Feedback comb y = x + g*LP(y[n-M]); precondition |g| < 1, damp in [0, 1) (exp(-2pi damp_hz/sr), 0 = no damping).
#[derive(Clone)]
pub(crate) struct Comb {
    l: Loop,
    g: f64,
}

impl Comb {
    pub(crate) fn new(delay_samples: usize, g: f64, damp: f64) -> Self {
        Self {
            l: Loop::new(delay_samples, damp),
            g,
        }
    }

    pub(crate) fn tick(&mut self, x: f64) -> f64 {
        let y = x + self.g * self.l.out();
        self.l.put(y);
        y
    }
}

/// Schroeder all-pass v = x + g*d, y = d - g*v with d = LP(v[n-M]); damp 0 = exact all-pass; precondition |g| < 1.
#[derive(Clone)]
pub(crate) struct Allpass {
    l: Loop,
    g: f64,
}

impl Allpass {
    pub(crate) fn new(delay_samples: usize, g: f64, damp: f64) -> Self {
        Self {
            l: Loop::new(delay_samples, damp),
            g,
        }
    }

    pub(crate) fn tick(&mut self, x: f64) -> f64 {
        let d = self.l.out();
        let v = x + self.g * d;
        self.l.put(v);
        d - self.g * v
    }
}

// ---------------------------------------------------------------- drive

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Drive {
    Soft,
    Hard,
    Fold,
}

/// Waveshaper on u = x*gain (gain linear): Soft = Pade tanh u(27+u^2)/(27+9u^2) on u clamped to +-3, Hard = clamp +-1, Fold = triangle fold into +-1.
pub(crate) fn drive(x: f64, gain: f64, d: Drive) -> f64 {
    let u = x * gain;
    match d {
        Drive::Soft => {
            let u = u.clamp(-3., 3.);
            u * (27. + u * u) / (27. + 9. * u * u)
        }
        Drive::Hard => u.clamp(-1., 1.),
        Drive::Fold => 1. - 4. * (wrap((u + 1.) / 4.) - 0.5).abs(),
    }
}

// ---------------------------------------------------------------- modal

/// One resonant mode: frequency, time to fall 60 dB, impulse amplitude.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mode {
    pub hz: f64,
    pub t60_s: f64,
    pub amp: f64,
}

#[derive(Clone)]
struct Resonator {
    b: f64,
    c1: f64,
    c2: f64,
    inv_sin2: f64,
    y1: f64,
    y2: f64,
}

/// Two-pole resonator bank, impulse response amp*r^n*sin(w(n+1)) per mode; modes with hz outside (0, sr/2), t60_s <= 0 or amp 0 are left out.
#[derive(Clone)]
pub(crate) struct Modal {
    res: Vec<Resonator>,
}

impl Modal {
    pub(crate) fn new(modes: &[Mode], sr: f64) -> Self {
        let res = modes
            .iter()
            .filter(|m| m.hz > 0. && m.hz < 0.5 * sr && m.t60_s > 0. && m.amp != 0.)
            .map(|m| {
                let w = TAU * m.hz / sr;
                let r = (-LN_1000 / (m.t60_s * sr)).exp();
                let s = w.sin();
                Resonator {
                    b: m.amp * s,
                    c1: 2. * r * w.cos(),
                    c2: r * r,
                    inv_sin2: 1. / (s * s),
                    y1: 0.,
                    y2: 0.,
                }
            })
            .collect();
        Self { res }
    }

    pub(crate) fn tick(&mut self, x: f64) -> f64 {
        let mut sum = 0.;
        for m in &mut self.res {
            let y = ftz(m.b * x + m.c1 * m.y1 - m.c2 * m.y2);
            m.y2 = m.y1;
            m.y1 = y;
            sum += y;
        }
        sum
    }

    /// True when the sum of the modes' current amplitudes is below `floor` (linear amplitude: -90 dB = 3.16e-5).
    pub(crate) fn silent(&self, floor: f64) -> bool {
        // (y1^2 - 2r cos w y1 y2 + r^2 y2^2)/sin^2 w is the squared envelope of a free decaying sinusoid.
        let sum: f64 = self
            .res
            .iter()
            .map(|m| {
                ((m.y1 * m.y1 - m.c1 * m.y1 * m.y2 + m.c2 * m.y2 * m.y2) * m.inv_sin2)
                    .max(0.)
                    .sqrt()
            })
            .sum();
        sum < floor
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Shape {
    Bar,
    Plate,
    Membrane,
    Bell,
    Str,
}

/// Young's modulus Pa, density kg/m^3, loss factor eta, Hertz contact time ms at 1 m/s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Material {
    pub e: f64,
    pub rho: f64,
    pub eta: f64,
    pub contact_ms: f64,
}

/// Built-in materials (from memory, needs check: E and rho from handbooks, eta and contact_ms by listening).
pub(crate) const MATERIALS: [(&str, Material); 12] = [
    (
        "steel",
        Material {
            e: 200e9,
            rho: 7850.,
            eta: 0.001,
            contact_ms: 0.1,
        },
    ),
    (
        "aluminium",
        Material {
            e: 69e9,
            rho: 2700.,
            eta: 0.001,
            contact_ms: 0.1,
        },
    ),
    (
        "iron",
        Material {
            e: 110e9,
            rho: 7200.,
            eta: 0.003,
            contact_ms: 0.1,
        },
    ),
    (
        "brass",
        Material {
            e: 100e9,
            rho: 8500.,
            eta: 0.001,
            contact_ms: 0.1,
        },
    ),
    (
        "glass",
        Material {
            e: 70e9,
            rho: 2500.,
            eta: 0.002,
            contact_ms: 0.1,
        },
    ),
    (
        "ceramic",
        Material {
            e: 70e9,
            rho: 2400.,
            eta: 0.004,
            contact_ms: 0.2,
        },
    ),
    (
        "stone",
        Material {
            e: 50e9,
            rho: 2700.,
            eta: 0.01,
            contact_ms: 0.5,
        },
    ),
    (
        "ice",
        Material {
            e: 9e9,
            rho: 917.,
            eta: 0.005,
            contact_ms: 0.5,
        },
    ),
    (
        "concrete",
        Material {
            e: 30e9,
            rho: 2400.,
            eta: 0.02,
            contact_ms: 0.5,
        },
    ),
    (
        "wood",
        Material {
            e: 11e9,
            rho: 600.,
            eta: 0.01,
            contact_ms: 1.,
        },
    ),
    (
        "plastic",
        Material {
            e: 2.5e9,
            rho: 1100.,
            eta: 0.03,
            contact_ms: 3.,
        },
    ),
    (
        "rubber",
        Material {
            e: 1e7,
            rho: 1100.,
            eta: 0.3,
            contact_ms: 8.,
        },
    ),
];

pub(crate) fn material(name: &str) -> Option<Material> {
    MATERIALS.iter().find(|(n, _)| *n == name).map(|&(_, m)| m)
}

/// Free-free Euler-Bernoulli beam roots beta_k*L of cos x cosh x = 1; later roots are (2k+1)pi/2.
const BAR_BL: [f64; 4] = [4.730_040_745, 7.853_204_624, 10.995_607_838, 14.137_165_491];
/// Poisson's ratio of every plate.
const POISSON: f64 = 0.3;
/// Zeros j_mn of the Bessel functions J_m in ascending order (ideal membrane modes = j_mn/j_01).
const MEMBRANE_J: [f64; 24] = [
    2.404_826, 3.831_706, 5.135_622, 5.520_078, 6.380_162, 7.015_587, 7.588_342, 8.417_244,
    8.653_728, 8.771_484, 9.761_023, 9.936_110, 10.173_468, 11.064_709, 11.086_370, 11.619_841,
    11.791_534, 12.225_092, 12.338_604, 13.015_201, 13.323_692, 13.354_300, 13.589_290, 14.372_537,
];
/// Church-bell partials relative to the prime (hum, prime, tierce, quint, nominal, ...) (from memory, needs check).
const BELL_RATIOS: [f64; 8] = [0.5, 1., 1.2, 1.5, 2., 2.5, 2.67, 3.];

/// Half-sine contact force spectrum magnitude for contact time `tc` s (1 at 0 Hz).
fn contact(f: f64, tc: f64) -> f64 {
    let u = 2. * f * tc;
    let den = 1. - u * u;
    if den.abs() < 1e-9 {
        PI / 4.
    } else {
        ((PI * f * tc).cos() / den).abs()
    }
}

/// Up to `n` modes (bell <= 8, membrane <= 24) of a struck object, ascending in hz (spec 2.4): `hz` sets the
/// lowest mode (bell: the prime, hum = hz/2); without it bar uses the beam formula and the others the plate f11;
/// t60 = ln(1000)/(pi eta f) capped at max_t60; amp = speed * mode shape at `strike` * contact spectrum.
/// Precondition size_m, thick_m, aspect, e, rho > 0 and speed >= 0.
#[allow(clippy::too_many_arguments)]
pub(crate) fn modal_modes(
    s: Shape,
    m: &Material,
    size_m: f64,
    thick_m: f64,
    aspect: f64,
    hz: Option<f64>,
    strike: [f64; 2],
    speed: f64,
    max_t60: f64,
    n: usize,
) -> Vec<Mode> {
    let [x, y] = strike;
    let side_b = aspect * size_m;
    let bending = m.e * thick_m.powi(3) / (12. * (1. - POISSON * POISSON));
    let plate_hz = |i: usize, j: usize| {
        PI / 2.
            * ((i as f64 / size_m).powi(2) + (j as f64 / side_b).powi(2))
            * (bending / (m.rho * thick_m)).sqrt()
    };
    let f1 = hz.unwrap_or_else(|| plate_hz(1, 1));
    let shape: Vec<(f64, f64)> = match s {
        Shape::Bar => {
            let f = hz.unwrap_or_else(|| {
                BAR_BL[0].powi(2) / TAU * thick_m / (size_m * size_m) * (m.e / (12. * m.rho)).sqrt()
            });
            (1..=n)
                .map(|k| {
                    let bl = BAR_BL
                        .get(k - 1)
                        .copied()
                        .unwrap_or((2 * k + 1) as f64 * PI / 2.);
                    (
                        f * (bl / BAR_BL[0]).powi(2),
                        ((k as f64 + 0.5) * PI * x).sin().abs(),
                    )
                })
                .collect()
        }
        Shape::Plate => {
            let mut all = Vec::with_capacity(n * n);
            for i in 1..=n {
                for j in 1..=n {
                    all.push((plate_hz(i, j), i, j));
                }
            }
            all.sort_by(|a, b| a.0.total_cmp(&b.0));
            let scale = f1 / plate_hz(1, 1);
            all.into_iter()
                .take(n)
                .map(|(f, i, j)| {
                    (
                        f * scale,
                        ((i as f64 * PI * x).sin() * (j as f64 * PI * y).sin()).abs(),
                    )
                })
                .collect()
        }
        Shape::Membrane => MEMBRANE_J
            .iter()
            .take(n)
            .enumerate()
            .map(|(k, j)| (f1 * j / MEMBRANE_J[0], 1. / ((k + 1) as f64).sqrt()))
            .collect(),
        Shape::Bell => BELL_RATIOS
            .iter()
            .take(n)
            .enumerate()
            .map(|(k, r)| (f1 * r, 1. / ((k + 1) as f64).sqrt()))
            .collect(),
        Shape::Str => (1..=n)
            .map(|k| (k as f64 * f1, (k as f64 * PI * x).sin().abs()))
            .collect(),
    };
    // Hertz contact: duration ~ v^(-1/5); MIN_POSITIVE keeps speed 0 finite (its amplitude is 0 anyway).
    let tc = m.contact_ms * 1e-3 * speed.max(f64::MIN_POSITIVE).powf(-0.2);
    shape
        .into_iter()
        .map(|(f, a)| Mode {
            hz: f,
            t60_s: (LN_1000 / (PI * m.eta * f)).min(max_t60),
            amp: speed * a * contact(f, tc),
        })
        .collect()
}

// ---------------------------------------------------------------- voice

/// Glottal source: band-limited pulse of duty `oq` per period, with jitter, shimmer, period doubling and breath.
#[derive(Clone)]
pub(crate) struct Glottal {
    noise: Noise,
    phase: f64,
    ratio: f64,
    amp: f64,
    odd: bool,
}

impl Glottal {
    pub(crate) fn new(seed: u32) -> Self {
        Self {
            noise: Noise::new(seed),
            phase: 0.,
            ratio: 1.,
            amp: 1.,
            odd: false,
        }
    }

    /// Each period redraws f0 x exp(jitter/100 * z) (jitter in %) and gain 10^(shimmer_db * z/20), z ~ N(0,1); every 2nd
    /// period x (1 - sub); adds breath * white while open (t < oq). Zero-mean, no tilt (apply OnePole tilt_hz after).
    /// Precondition f0 >= 0, 0 <= oq <= 1, sr > 0.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn tick(
        &mut self,
        f0: f64,
        oq: f64,
        jitter: f64,
        shimmer_db: f64,
        sub: f64,
        breath: f64,
        sr: f64,
    ) -> f64 {
        let t = self.phase;
        let dt = f0 * self.ratio / sr;
        let open = if t < oq { 1. } else { 0. };
        let y = self.amp * pulse(t, dt, oq) + breath * open * self.noise.white();
        self.phase += dt;
        if self.phase >= 1. {
            self.phase = wrap(self.phase);
            self.odd = !self.odd;
            self.ratio = (jitter / 100. * self.gauss()).exp();
            let sub_gain = if self.odd { 1. - sub } else { 1. };
            self.amp = 10f64.powf(shimmer_db * self.gauss() / 20.) * sub_gain;
        }
        y
    }

    /// Box-Muller standard normal (unit() is never 0).
    fn gauss(&mut self) -> f64 {
        (-2. * self.noise.unit().ln()).sqrt() * (TAU * self.noise.unit()).cos()
    }
}

/// Vocal tract length the formant ranges below refer to, m (from memory, needs check).
const TRACT_REF_M: f64 = 0.17;
/// Speed of sound in the vocal tract, m/s (from memory: makes 0.17 m give 500/1500/2500 Hz).
const TRACT_C_MPS: f64 = 340.;
/// F1 from closed to open jaw at TRACT_REF_M, Hz (from memory, needs check).
const F1_HZ: [f64; 2] = [300., 750.];
/// F2 from back to front tongue at TRACT_REF_M, Hz (from memory, needs check).
const F2_HZ: [f64; 2] = [900., 2200.];
/// Formant bandwidths F1..F5, Hz (from memory, needs check); each later formant adds the last step (50 Hz).
const FORMANT_BW_HZ: [f64; 5] = [60., 90., 120., 150., 200.];

/// (centre Hz, bandwidth Hz) of formants 1..=n: F1, F2 interpolate the ranges by open, front in [0, 1] and scale by
/// 0.17/tract_m; F3.. are the tube closed at the glottis, (2k-1)c/(4 tract_m). Precondition tract_m > 0.
pub(crate) fn formants(
    tract_m: f64,
    open: f64,
    front: f64,
    bw_scale: f64,
    n: usize,
) -> Vec<(f64, f64)> {
    let scale = TRACT_REF_M / tract_m;
    let step = FORMANT_BW_HZ[4] - FORMANT_BW_HZ[3];
    (1..=n)
        .map(|k| {
            let hz = match k {
                1 => (F1_HZ[0] + open * (F1_HZ[1] - F1_HZ[0])) * scale,
                2 => (F2_HZ[0] + front * (F2_HZ[1] - F2_HZ[0])) * scale,
                _ => (2 * k - 1) as f64 * TRACT_C_MPS / (4. * tract_m),
            };
            let bw = FORMANT_BW_HZ
                .get(k - 1)
                .copied()
                .unwrap_or_else(|| FORMANT_BW_HZ[4] + step * (k - 5) as f64);
            (hz, bw * bw_scale)
        })
        .collect()
}

/// Parallel band-pass bank, 0 dB at each centre (`Formant::default()` is empty); bands with hz <= 0,
/// hz >= MAX_HZ_FRAC*sr or bw <= 0 are muted.
#[derive(Clone, Default)]
pub(crate) struct Formant {
    bands: Vec<Option<Svf>>,
}

impl Formant {
    /// `f` = (centre Hz, bandwidth Hz) per band; filter state is kept, no allocation while the band count is unchanged.
    pub(crate) fn set(&mut self, f: &[(f64, f64)], sr: f64) {
        self.bands.resize(f.len(), None);
        for (band, &(hz, bw)) in self.bands.iter_mut().zip(f) {
            if hz > 0. && hz < MAX_HZ_FRAC * sr && bw > 0. {
                band.get_or_insert_with(Svf::new).set(hz, hz / bw, sr);
            } else {
                *band = None;
            }
        }
    }

    pub(crate) fn tick(&mut self, x: f64) -> f64 {
        self.bands
            .iter_mut()
            .flatten()
            .map(|b| b.tick(x, SvfMode::Bp))
            .sum()
    }
}

// ---------------------------------------------------------------- reverb

/// FDN line lengths relative to the cube's mean free path 2/3 size (from memory, needs a flutter listening check).
const FDN_SPREAD: [f64; 8] = [0.62, 0.71, 0.79, 0.88, 0.97, 1.09, 1.21, 1.37];
/// Output taps: rows 1 and 2 of the Hadamard matrix (input is row 0), so L, R and input are orthogonal.
const FDN_LEFT: [f64; 8] = [1., -1., 1., -1., 1., -1., 1., -1.];
const FDN_RIGHT: [f64; 8] = [1., 1., -1., -1., 1., 1., -1., -1.];
/// Sabine constant 24 ln10/c at c = 343 m/s, s/m.
const SABINE_S_PER_M: f64 = 0.161;

/// Sabine RT60 of a cube with edge size_m: 0.161 V/(S a) = 0.161 size_m/(6 absorption), s.
pub(crate) fn sabine_rt60(size_m: f64, absorption: f64) -> f64 {
    SABINE_S_PER_M * size_m / (6. * absorption)
}

fn is_prime(n: usize) -> bool {
    n >= 2
        && (2..)
            .take_while(|d| d * d <= n)
            .all(|d| !n.is_multiple_of(d))
}

/// Prime nearest to n (the lower one on a tie).
fn nearest_prime(n: usize) -> usize {
    let mut k = 0;
    loop {
        let lo = n.saturating_sub(k);
        if is_prime(lo) {
            return lo;
        }
        if is_prime(n + k) {
            return n + k;
        }
        k += 1;
    }
}

/// Orthonormal 8x8 Hadamard (Sylvester order) by fast Walsh transform: 24 adds + 8 scales.
fn hadamard8(v: &mut [f64; 8]) {
    let mut h = 1;
    while h < 8 {
        for i in (0..8).step_by(2 * h) {
            for j in i..i + h {
                let (a, b) = (v[j], v[j + h]);
                v[j] = a + b;
                v[j + h] = a - b;
            }
        }
        h *= 2;
    }
    for x in v.iter_mut() {
        *x *= FRAC_1_SQRT_8;
    }
}

/// 8-line feedback delay network (Jot 1991): distinct prime lengths from size_m/c, line gain 10^(-3 L/(sr rt60)),
/// one-pole damping at damp_hz per line, Hadamard feedback, stereo out. Precondition size_m, c, damp_hz > 0,
/// rt60_s >= 0 (infinite = lossless), predelay_s >= 0; memory ~ 8 * 8 B * 1.37 * (2/3) size_m/c * sr.
#[derive(Clone)]
pub(crate) struct Fdn {
    pre: DelayLine,
    pre_d: f64,
    lines: [Loop; 8],
    gain: [f64; 8],
}

impl Fdn {
    pub(crate) fn new(
        sr: f64,
        size_m: f64,
        rt60_s: f64,
        damp_hz: f64,
        predelay_s: f64,
        c: f64,
    ) -> Self {
        let mean = sr * (2. / 3.) * size_m / c;
        let mut prev = 0;
        let lens = FDN_SPREAD.map(|m| {
            let mut l = nearest_prime((mean * m).round() as usize);
            if l <= prev {
                l = prev + 1;
                while !is_prime(l) {
                    l += 1;
                }
            }
            prev = l;
            l
        });
        let damp = (-TAU * damp_hz / sr).exp();
        let pre_d = predelay_s * sr;
        Self {
            pre: DelayLine::new(pre_d.ceil() as usize),
            pre_d,
            lines: lens.map(|l| Loop::new(l, damp)),
            gain: lens.map(|l| 10f64.powf(-3. * l as f64 / (sr * rt60_s))),
        }
    }

    pub(crate) fn tick(&mut self, x: f64) -> [f64; 2] {
        self.pre.push(x);
        let input = self.pre.read(self.pre_d) * FRAC_1_SQRT_8;
        let mut v = [0.; 8];
        for ((v, l), g) in v.iter_mut().zip(&mut self.lines).zip(self.gain) {
            *v = l.out() * g;
        }
        let tap =
            |row: [f64; 8]| v.iter().zip(row).map(|(a, b)| a * b).sum::<f64>() * FRAC_1_SQRT_8;
        let out = [tap(FDN_LEFT), tap(FDN_RIGHT)];
        hadamard8(&mut v);
        for (l, v) in self.lines.iter_mut().zip(v) {
            l.put(v + input);
        }
        out
    }
}

// ---------------------------------------------------------------- limiter

/// Look-ahead sample-peak limiter: output = input delayed round(look_s*sr) frames, |output| <= 10^(ceiling_db/20).
/// Gain = box average over the look-ahead of (sliding minimum of the needed gain, released by a one-pole).
/// Precondition look_s >= 0, release_s >= 0.
#[derive(Clone)]
pub(crate) struct Limiter {
    ceiling: f64,
    release: f64,
    held: VecDeque<(u64, f64)>,
    ring: Vec<([f64; 2], f64)>,
    pos: usize,
    sum: f64,
    env: f64,
    n: u64,
}

impl Limiter {
    pub(crate) fn new(sr: f64, ceiling_db: f64, look_s: f64, release_s: f64) -> Self {
        let len = (look_s * sr).round() as usize + 1;
        Self {
            ceiling: 10f64.powf(ceiling_db / 20.),
            release: (-1. / (release_s * sr)).exp(),
            held: VecDeque::with_capacity(len + 1),
            ring: vec![([0.; 2], 1.); len],
            pos: 0,
            sum: len as f64,
            env: 1.,
            n: 0,
        }
    }

    /// Returns the delayed, limited frame and the linear gain applied to it (1 = no reduction).
    pub(crate) fn tick(&mut self, x: [f64; 2]) -> ([f64; 2], f64) {
        let len = self.ring.len();
        let peak = x[0].abs().max(x[1].abs());
        let need = if peak > self.ceiling {
            self.ceiling / peak
        } else {
            1.
        };
        // Monotonic deque: the front is the minimum needed gain over the last `len` frames.
        while self.held.back().is_some_and(|&(_, g)| g >= need) {
            self.held.pop_back();
        }
        self.held.push_back((self.n, need));
        while self
            .held
            .front()
            .is_some_and(|&(i, _)| i + len as u64 <= self.n)
        {
            self.held.pop_front();
        }
        let hold = self.held[0].1;
        self.env = if hold < self.env {
            hold
        } else {
            hold + (self.env - hold) * self.release
        };
        let i = self.pos;
        self.sum += self.env - self.ring[i].1;
        self.ring[i] = (x, self.env);
        self.pos = next(i, len);
        if self.pos == 0 {
            // Exact re-sum once per lap keeps the running sum from drifting.
            self.sum = self.ring.iter().map(|r| r.1).sum();
        }
        self.n += 1;
        let g = self.sum / len as f64;
        let y = self.ring[self.pos].0;
        ([y[0] * g, y[1] * g], g)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::SQRT_2;

    const SR: f64 = 48000.;

    fn rms(x: &[f64]) -> f64 {
        (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt()
    }

    fn fft(a: &mut [(f64, f64)]) {
        let n = a.len();
        for i in 0..n {
            let j = i.reverse_bits() >> (usize::BITS - n.trailing_zeros());
            if i < j {
                a.swap(i, j);
            }
        }
        let mut width = 2;
        while width <= n {
            let (si, co) = (-TAU / width as f64).sin_cos();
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

    /// Least-squares slope, dB per octave, of the mean power density in the octave bands 125 Hz..8 kHz.
    fn psd_slope(mut src: impl FnMut() -> f64) -> f64 {
        const SEG: usize = 4096;
        let mut psd = vec![0.; SEG / 2];
        for _ in 0..128 {
            let mut a: Vec<(f64, f64)> = (0..SEG)
                .map(|i| {
                    (
                        src() * (0.5 - 0.5 * (TAU * i as f64 / SEG as f64).cos()),
                        0.,
                    )
                })
                .collect();
            fft(&mut a);
            for (p, &(r, i)) in psd.iter_mut().zip(&a) {
                *p += r * r + i * i;
            }
        }
        let db: Vec<f64> = (0..7)
            .map(|o| {
                let c = 125. * 2f64.powi(o);
                let band: Vec<f64> = (1..SEG / 2)
                    .filter(|&k| {
                        let f = k as f64 * SR / SEG as f64;
                        f >= c / SQRT_2 && f < c * SQRT_2
                    })
                    .map(|k| psd[k])
                    .collect();
                10. * (band.iter().sum::<f64>() / band.len() as f64).log10()
            })
            .collect();
        let mean = db.iter().sum::<f64>() / 7.;
        db.iter()
            .enumerate()
            .map(|(o, d)| (o as f64 - 3.) * (d - mean))
            .sum::<f64>()
            / 28.
    }

    #[test]
    fn table_sine_440() {
        let inc = (440. / SR * CYCLE).round() as u32;
        let (mut osc, mut fm) = (Osc::new(0), Osc::new(0));
        let (mut up, mut prev) = (0, 0.);
        for n in 0..48000u32 {
            let p = inc.wrapping_mul(n) as f64 * TAU / CYCLE;
            let y = osc.tick(Wave::Sine, inc, 0.);
            assert!((y - p.sin()).abs() < 1e-7, "{n} {y}");
            assert!((fm.tick(Wave::Sine, inc, 0.5) - (p + 0.5).sin()).abs() < 1e-7);
            if prev < 0. && y >= 0. {
                up += 1;
            }
            prev = y;
        }
        assert!((up - 440i32).abs() <= 1, "{up}");
        for w in [Wave::Saw, Wave::Square, Wave::Triangle, Wave::Pulse(0.25)] {
            let mut o = Osc::new(0);
            let y: Vec<f64> = (0..48000).map(|_| o.tick(w, inc, 0.)).collect();
            let mean = y.iter().sum::<f64>() / y.len() as f64;
            assert!(
                mean.abs() < 0.01 && y.iter().all(|v| v.abs() <= 1.6),
                "{w:?} {mean}"
            );
        }
    }

    #[test]
    fn svf_matches_bilinear_butterworth() {
        // Steady-state gain over whole periods of the test tone (24000 samples hold whole periods of each).
        let gain_db = |hz: f64, m: SvfMode, fc: f64, q: f64| {
            let mut f = Svf::new();
            f.set(fc, q, SR);
            let x: Vec<f64> = (0..48000)
                .map(|n| (TAU * hz * n as f64 / SR).sin())
                .collect();
            let y: Vec<f64> = x.iter().map(|&v| f.tick(v, m)).collect();
            20. * (rms(&y[24000..]) / rms(&x[24000..])).log10()
        };
        let warp = |f: f64| (PI * f / SR).tan();
        for hz in [2000., 10000.] {
            let want = -10. * (1. + (warp(hz) / warp(1000.)).powi(4)).log10();
            let got = gain_db(hz, SvfMode::Lp, 1000., FRAC_1_SQRT_2);
            assert!((got - want).abs() < 0.02, "{hz}: {got} vs {want}");
        }
        assert!((gain_db(2000., SvfMode::Lp, 1000., FRAC_1_SQRT_2) + 12.37).abs() < 0.02);
        assert!(gain_db(1000., SvfMode::Bp, 1000., 2.).abs() < 0.01);
        assert!((gain_db(1000., SvfMode::Peak(6.), 1000., 1.) - 6.).abs() < 0.01);
        assert!((gain_db(1000., SvfMode::Peak(-9.), 1000., 1.) + 9.).abs() < 0.01);
    }

    #[test]
    fn modal_t60_and_silence() {
        let mut m = Modal::new(
            &[Mode {
                hz: 500.,
                t60_s: 1.,
                amp: 1.,
            }],
            SR,
        );
        let y: Vec<f64> = (0..72000)
            .map(|n| m.tick(if n == 0 { 1. } else { 0. }))
            .collect();
        // 500 Hz repeats its phase every second, so one T60 later the sample is exactly 60 dB down.
        for n in [24, 100, 1000] {
            assert!((y[n + 48000] / y[n] - 1e-3).abs() < 1e-9, "{n}");
        }
        let mut m = Modal::new(
            &[Mode {
                hz: 500.,
                t60_s: 1.,
                amp: 1.,
            }],
            SR,
        );
        m.tick(1.);
        assert!(!m.silent(0.999) && m.silent(1.001));
        for n in 1..57600 {
            m.tick(0.);
            if n == 24000 {
                assert!(!m.silent(1e-3));
            }
        }
        assert!(m.silent(1e-3));
        assert!(
            Modal::new(
                &[Mode {
                    hz: 30000.,
                    t60_s: 1.,
                    amp: 1.
                }],
                SR
            )
            .silent(1e-9)
        );
    }

    #[test]
    fn modal_modes_follow_beam_and_plate_formulas() {
        let steel = material("steel").expect("steel");
        let bar = modal_modes(
            Shape::Bar,
            &steel,
            0.5,
            0.01,
            0.7,
            None,
            [0.37, 0.41],
            1.,
            4.,
            16,
        );
        let f1 = 4.730_040_745f64.powi(2) / TAU * 0.01 / 0.25 * (200e9f64 / (12. * 7850.)).sqrt();
        assert_eq!(bar.len(), 16);
        assert!((bar[0].hz / f1 - 1.).abs() < 1e-12 && (bar[0].hz - 207.54).abs() < 0.01);
        assert!((bar[1].hz / bar[0].hz - (7.853_204_624f64 / 4.730_040_745).powi(2)).abs() < 1e-9);
        assert_eq!(bar[0].t60_s, 4.);
        assert!((bar[1].t60_s - 1000f64.ln() / (PI * 0.001 * bar[1].hz)).abs() < 1e-9);
        let plate = modal_modes(
            Shape::Plate,
            &steel,
            0.3,
            0.01,
            1.,
            Some(200.),
            [0.37, 0.41],
            2.,
            4.,
            6,
        );
        let ratios: Vec<f64> = plate.iter().map(|m| m.hz / 200.).collect();
        for (r, want) in ratios.iter().zip([1., 2.5, 2.5, 4., 5., 5.]) {
            assert!((r - want).abs() < 1e-12, "{ratios:?}");
        }
        // Amplitude scales with speed; a half-sine contact of 0.1 ms barely filters 200 Hz.
        let a1 = (0.37 * PI).sin() * (0.41 * PI).sin() * 2.;
        assert!((plate[0].amp / a1 - 1.).abs() < 1e-3);
        assert_eq!(
            modal_modes(
                Shape::Bell,
                &steel,
                0.3,
                0.01,
                1.,
                Some(400.),
                [0.5; 2],
                1.,
                4.,
                16
            )
            .len(),
            8
        );
        assert!(
            modal_modes(
                Shape::Str,
                &steel,
                0.3,
                0.01,
                1.,
                Some(100.),
                [0.5; 2],
                0.,
                4.,
                4
            )
            .iter()
            .all(|m| m.amp == 0.)
        );
        assert!(material("unobtainium").is_none());
    }

    #[test]
    fn pink_and_brown_slopes() {
        let mut n = Noise::new(3);
        let pink = psd_slope(|| n.pink());
        assert!((pink + 3.).abs() < 0.5, "{pink}");
        let brown = psd_slope(|| n.brown());
        assert!((brown + 6.).abs() < 0.7, "{brown}");
        let white = psd_slope(|| n.white());
        assert!(white.abs() < 0.3, "{white}");
        fn level(mut f: impl FnMut() -> f64) -> f64 {
            rms(&(0..1 << 19).map(|_| f()).collect::<Vec<_>>())
        }
        let w = level(|| n.white());
        assert!((w - 1. / 3f64.sqrt()).abs() < 0.005);
        let (p, b) = (level(|| n.pink()), level(|| n.brown()));
        for c in [p, b] {
            assert!((c / w - 1.).abs() < 0.08, "{c} vs {w}");
        }
    }

    #[test]
    fn hadamard_is_orthonormal() {
        let col = |i: usize| {
            let mut a = [0.; 8];
            a[i] = 1.;
            hadamard8(&mut a);
            a
        };
        for i in 0..8 {
            for j in 0..8 {
                let dot: f64 = col(i).iter().zip(col(j)).map(|(a, b)| a * b).sum();
                assert!((dot - if i == j { 1. } else { 0. }).abs() < 1e-15);
            }
            let mut twice = col(i);
            hadamard8(&mut twice);
            assert!(
                twice
                    .iter()
                    .enumerate()
                    .all(|(k, v)| (v - if k == i { 1. } else { 0. }).abs() < 1e-15)
            );
        }
    }

    #[test]
    fn fdn_decays_at_rt60() {
        // Every path of total delay n passes lines summing to n samples, so it carries 10^(-3n/(sr rt60)) exactly.
        let run = |rt60: f64| {
            let mut f = Fdn::new(SR, 8., rt60, 1e12, 0., 343.);
            (0..96000)
                .map(|n| f.tick(if n == 0 { 1. } else { 0. }))
                .collect::<Vec<_>>()
        };
        let (lossless, decayed) = (run(f64::INFINITY), run(1.));
        let peak = lossless.iter().flatten().fold(0f64, |a, v| a.max(v.abs()));
        assert!(peak > 0.01 && peak <= 1.);
        for (n, (a, b)) in lossless.iter().zip(&decayed).enumerate() {
            let k = 10f64.powf(-3. * n as f64 / SR);
            assert!(
                (b[0] - a[0] * k).abs() < 1e-12 && (b[1] - a[1] * k).abs() < 1e-12,
                "{n}"
            );
        }
        assert!((sabine_rt60(8., 0.3) - 0.161 * 8. / 1.8).abs() < 1e-12);
    }

    #[test]
    fn limiter_holds_ceiling_and_passes_quiet_input() {
        let ceiling = 10f64.powf(-1. / 20.);
        let mut lim = Limiter::new(SR, -1., 0.0015, 0.05);
        let mut least = 1f64;
        for n in 0..48000 {
            let s = 4. * (TAU * 1000. * n as f64 / SR).sin();
            let (y, g) = lim.tick([s, -0.5 * s]);
            assert!(
                y[0].abs() <= ceiling * (1. + 1e-12) && y[1].abs() <= ceiling * (1. + 1e-12),
                "{n}"
            );
            least = least.min(g);
        }
        assert!((least - ceiling / 4.).abs() < 1e-9, "{least}");
        let mut lim = Limiter::new(SR, -1., 0.0015, 0.05);
        let x: Vec<f64> = (0..4000)
            .map(|n| 0.5 * (TAU * 997. * n as f64 / SR).sin())
            .collect();
        for (n, &s) in x.iter().enumerate() {
            let (y, g) = lim.tick([s, -s]);
            let want = if n >= 72 { x[n - 72] } else { 0. };
            assert!(g == 1. && y[0] == want && y[1] == -want, "{n}");
        }
    }

    #[test]
    fn delay_line_hermite_is_exact_for_quadratics() {
        let mut d = DelayLine::new(16);
        for k in 0..20 {
            d.push((k * k) as f64);
        }
        assert!((d.read(3.25) - 15.75 * 15.75).abs() < 1e-9);
        assert_eq!(d.read(0.), 361.);
        assert_eq!(d.read(16.), 9.);
    }

    #[test]
    fn allpass_keeps_energy_and_comb_feeds_back() {
        let mut a = Allpass::new(7, 0.5, 0.);
        let energy: f64 = (0..2000)
            .map(|n| a.tick(if n == 0 { 1. } else { 0. }).powi(2))
            .sum();
        assert!((energy - 1.).abs() < 1e-12, "{energy}");
        let mut c = Comb::new(5, 0.5, 0.);
        let y: Vec<f64> = (0..11)
            .map(|n| c.tick(if n == 0 { 1. } else { 0. }))
            .collect();
        assert_eq!((y[0], y[5], y[10], y[3]), (1., 0.5, 0.25, 0.));
    }

    #[test]
    fn drive_shapes() {
        assert_eq!(drive(1., 3., Drive::Soft), 1.);
        assert_eq!(drive(-5., 1., Drive::Soft), -1.);
        assert!((drive(0.5, 1., Drive::Soft) - 0.5 * 27.25 / 29.25).abs() < 1e-15);
        assert_eq!(drive(0.5, 4., Drive::Hard), 1.);
        assert!((drive(1.5, 1., Drive::Fold) - 0.5).abs() < 1e-12);
        assert!((drive(3., 1., Drive::Fold) + 1.).abs() < 1e-12);
        assert!((drive(0.3, 1., Drive::Fold) - 0.3).abs() < 1e-12);
    }

    #[test]
    fn dust_rate_and_amplitude() {
        let mut d = Dust::new(5);
        let mut hits = 0;
        for _ in 0..100_000 {
            let y = d.tick(0.01, 0.);
            if y != 0. {
                hits += 1;
                assert!((0.5..=1.).contains(&y.abs()));
            }
        }
        assert!((hits - 1000i32).abs() < 100, "{hits}");
    }

    #[test]
    fn glottal_period_and_formants() {
        let mut g = Glottal::new(9);
        let (mut up, mut prev) = (0, 0.);
        for _ in 0..48000 {
            let y = g.tick(100., 0.5, 0., 0., 0., 0., SR);
            if prev < 0. && y >= 0. {
                up += 1;
            }
            prev = y;
        }
        assert!((up - 100i32).abs() <= 1, "{up}");
        let neutral = formants(0.17, 0.5, 0.5, 1., 5);
        let want = [
            (525., 60.),
            (1550., 90.),
            (2500., 120.),
            (3500., 150.),
            (4500., 200.),
        ];
        for (a, b) in neutral.iter().zip(want) {
            assert!(
                (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9,
                "{neutral:?}"
            );
        }
        for (a, b) in formants(0.34, 0.5, 0.5, 1., 6).iter().zip(&neutral) {
            assert!((a.0 * 2. - b.0).abs() < 1e-9 && a.1 == b.1);
        }
        let mut f = Formant::default();
        f.set(&[(1000., 100.), (30000., 100.)], SR);
        let x: Vec<f64> = (0..48000)
            .map(|n| (TAU * 1000. * n as f64 / SR).sin())
            .collect();
        let y: Vec<f64> = x.iter().map(|&v| f.tick(v)).collect();
        assert!((rms(&y[24000..]) / rms(&x[24000..]) - 1.).abs() < 1e-3);
    }
}
