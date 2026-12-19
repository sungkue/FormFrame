//! Auto exposure (w3l 2.3, PLAN I10): one exposure gain per shot, from the median display luma of the subject's
//! pixels on one frame, or continuous metering from GPU RGB readbacks.
use crate::{film::Film, image::Image};
use std::sync::Mutex;

/// Rec.709 luma weights on the sRGB-encoded channels: the display luma the band is stated in.
const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];
/// The gain is searched in 2^-4 ..= 2^4.
const MAX_STOPS: f64 = 4.0;

/// One shot-level display probe. Never sample a second framebuffer for these statistics.
/// Near-neutral midtones vote for gray-world correction. Restrict gains to a tenth of a
/// stop, and attenuate them when few neutral pixels exist, preserving intentional casts.
#[derive(Clone, Copy)]
pub(super) struct Probe {
    pub balance: [f32; 3],
    /// Fractions of near-black and near-white pixels, respectively.
    pub tails: [f64; 2],
    pub median: f64,
}

impl Probe {
    pub fn read(rgb: &Image, depth: Option<&[f32]>) -> Option<Self> {
        let mut hist = [0u64; 256];
        let mut sum = [0.; 3];
        let mut neutrals = 0u64;
        let pixels = rgb.rgb.as_chunks::<3>().0;
        for (i, px) in pixels.iter().enumerate() {
            if depth.is_some_and(|z| z[i] <= 0.) {
                continue;
            }
            let y: f64 = px.iter().zip(LUMA).map(|(&c, k)| f64::from(c) * k).sum();
            hist[y.round() as usize] += 1;
            let hi = *px.iter().max().unwrap();
            let lo = *px.iter().min().unwrap();
            if hi as usize >= HIGHLIGHT || lo as usize <= BLACK || (hi - lo) > hi / 6 {
                continue;
            }
            neutrals += 1;
            for k in 0..3 {
                sum[k] += f64::from(px[k]);
            }
        }
        let total: u64 = hist.iter().sum();
        if total == 0 {
            return None;
        }
        let mut below = 0;
        let median = hist.iter().position(|&n| {
            below += n;
            2 * below >= total
        })? as f64
            / 255.;
        let tails = [
            hist[..BLACK].iter().sum::<u64>(),
            hist[HIGHLIGHT..].iter().sum::<u64>(),
        ]
        .map(|n| n as f64 / total as f64);
        let mut balance = [1.; 3];
        // Colour balance is applied to the whole image, including authored backdrops.
        // Keep their RGB intact whenever the exposure mask excluded any pixels.
        if neutrals > 0 && total as usize == pixels.len() {
            let grey: f64 = sum.iter().zip(LUMA).map(|(&c, k)| c * k).sum();
            let confidence = (neutrals as f64 / total as f64).sqrt();
            balance = sum.map(|c| {
                let stops = (0.5 * confidence * (grey / c).log2()).clamp(-0.1, 0.1);
                if stops.abs() < 1. / 255. {
                    1.
                } else {
                    stops.exp2() as f32
                }
            });
        }
        Some(Self {
            balance,
            tails,
            median,
        })
    }

    /// Bias towards recovering the larger tail, without crossing a requested median
    /// band edge. Skip flat black/white frames where inversion has no useful signal.
    pub fn protect(&self, y: f64, band: [f64; 2], film: &Film) -> f64 {
        let [dark, bright] = self.tails;
        let stops = dark - bright;
        if stops.abs() < 1. / 255. || dark + bright >= 1. || y < band[0] || y > band[1] {
            return 1.;
        }
        let edge = if stops > 0. { band[1] } else { band[0] };
        let limit = (grey(film, edge) / grey(film, y)).log2().abs();
        stops.clamp(-limit, limit).exp2()
    }

    pub fn apply_cpu(balance: [f32; 3], image: &mut Image) {
        let table = balance
            .map(|gain| std::array::from_fn::<_, 256, _>(|v| (v as f32 * gain).round() as u8));
        for px in image.rgb.as_chunks_mut::<3>().0 {
            for k in 0..3 {
                px[k] = table[k][px[k] as usize];
            }
        }
    }
}

/// The exposure gain that brings the weighted median display luma Y (0..1) of `rgb` into `band`. `weight` holds one
/// weight per pixel (0 = not pooled) from the readback `hero_mask`. The gain puts Y on the
/// nearer band edge: on the PBR path (exposure scales scene light before the display curve) Y and the edge are
/// inverted to scene grey through `Film::display_luma` (bisection on log2); on the legacy path (exposure scales the
/// display-encoded colour) the gain is their ratio. The gain is clamped to 2^-4 ..= 2^4. Returns `(gain, [Y, Y
/// predicted after the gain])`, Y rounded to 3 decimals; None when Y is inside the band or no pixel is pooled.
pub(super) fn meter(
    rgb: &Image,
    weight: &[u8],
    band: [f64; 2],
    film: &Film,
) -> Option<(f64, [f64; 2])> {
    let mut hist = [0u64; 256];
    for (px, &w) in rgb.rgb.as_chunks::<3>().0.iter().zip(weight) {
        if w > 0 {
            let y: f64 = px.iter().zip(LUMA).map(|(&c, k)| f64::from(c) * k).sum();
            hist[y.round() as usize] += u64::from(w);
        }
    }
    let total: u64 = hist.iter().sum();
    let mut below = 0;
    let median = hist.iter().position(|&n| {
        below += n;
        total > 0 && 2 * below >= total
    })?;
    adjust(median as f64 / 255., band, film)
}

pub(super) fn adjust(y: f64, band: [f64; 2], film: &Film) -> Option<(f64, [f64; 2])> {
    let edge = if y < band[0] {
        band[0]
    } else if y > band[1] {
        band[1]
    } else {
        return None;
    };
    let scene = |display: f64| {
        if film.pbr {
            grey(film, display)
        } else {
            display
        }
    };
    let now = scene(y);
    let limit = MAX_STOPS.exp2();
    let gain = (scene(edge) / now).clamp(1. / limit, limit);
    let after = if film.pbr {
        film.display_luma(now * gain)
    } else {
        (y * gain).min(1.)
    };
    let round = |x: f64| (x * 1000.).round() / 1000.;
    Some((gain, [round(y), round(after)]))
}

fn grey(film: &Film, target: f64) -> f64 {
    let (mut lo, mut hi) = (-24f64, 24f64);
    for _ in 0..48 {
        let mid = 0.5 * (lo + hi);
        if film.display_luma(mid.exp2()) < target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (0.5 * (lo + hi)).exp2()
}

/// Estimate linear light from the already rendered frame. Clipped highlights have
/// no recoverable HDR value, so cap the inverse at four stops above white.
#[allow(clippy::type_complexity)]
pub(super) struct Temporal {
    linear: [f64; 256],
    blend: f64,
    /// `film.cinematic`: seconds per frame, and the flash guard's `([key, highlight] light of the last pooled frame,
    /// seconds skipped since)`.
    cinematic: Option<(f64, Mutex<([f64; 2], f64)>)>,
}

/// Continuous gain range.
const GAIN: [f64; 2] = [0.53, 2.];
/// Cinematic: display luma codes under this are not pooled, so letterbox and pillarbox bars, fades and black
/// backdrops cannot open the exposure.
const BLACK: usize = 4;
/// Cinematic: the lit pixels' 95th percentile is kept at or under this display code, for at most one stop of gain.
const HIGHLIGHT: usize = 245;
/// Cinematic: a frame whose key or highlight light is over `FLASH` times the last pooled frame's is skipped as a
/// flash; light that stays `FLASH_HOLD_S` is a new scene and is pooled.
const FLASH: f64 = 2.;
const FLASH_HOLD_S: f64 = 0.25;
/// Cinematic adaptation time constants (s) on stops: closing down is faster than opening up.
const CLOSE_S: f64 = 0.5;
const OPEN_S: f64 = 1.;

/// Partial compensation for a scene-linear mean: gain 1 at 0.43, towards `GAIN`'s ends in darkness and in light.
fn compensate(mean: f64) -> f64 {
    (0.68 / (0.25 + mean)).clamp(GAIN[0], GAIN[1])
}

impl Temporal {
    pub(super) fn new(film: &Film, fps: f64) -> Self {
        Self {
            linear: std::array::from_fn(|v| grey(film, v as f64 / 255.).min(16.)),
            blend: 1. - (-1.7 / fps).exp(),
            cinematic: film
                .cinematic
                .then(|| (1. / fps, Mutex::new(([f64::INFINITY; 2], 0.)))),
        }
    }

    /// Cinematic metering on the same 8-bit readback. The histogram is of display luma codes, not HDR:
    /// a code maps back to scene light through `linear`, and a clipped pixel only bounds its light from below.
    /// The key is the log trimean (quartiles) of the lit pixels; the gain follows `compensate`, gives up to one stop
    /// to keep the 95th percentile under `HIGHLIGHT`, and moves in stops with time constants in seconds.
    fn update_cinematic(
        &self,
        rgb: &Image,
        applied: f64,
        current: f64,
        dt: f64,
        flash: &Mutex<([f64; 2], f64)>,
    ) -> f64 {
        let mut hist = [0u32; 256];
        // every pixel: a sparse grid aliases with fine patterns that move
        for &[r, g, b] in rgb.rgb.as_chunks::<3>().0 {
            // `LUMA` in 16-bit fixed point
            let y = 13933 * u32::from(r) + 46871 * u32::from(g) + 4732 * u32::from(b);
            hist[((y + 32768) >> 16) as usize] += 1;
        }
        let lit: u32 = hist[BLACK..].iter().sum();
        // under 1% lit (fade, black frame): nothing to meter, hold
        if 100 * u64::from(lit) < u64::from(hist.iter().sum::<u32>().max(1)) {
            return current;
        }
        // scene light, gain undone, under which `q` of the lit pixels fall
        let level = |q: f64| {
            let mut seen = 0;
            let code = (BLACK..255)
                .find(|&c| {
                    seen += hist[c];
                    f64::from(seen) >= q * f64::from(lit)
                })
                .unwrap_or(255);
            self.linear[code] / applied
        };
        let key = (level(0.25) * level(0.5).powi(2) * level(0.75)).powf(0.25);
        let high = level(0.95);
        let mut flash = flash.lock().unwrap();
        let ([last_key, last_high], skipped) = *flash;
        if (key > FLASH * last_key || high > FLASH * last_high) && skipped < FLASH_HOLD_S {
            flash.1 += dt;
            return current;
        }
        *flash = ([key, high], 0.);
        // a log average sits near 18% grey where the mean `compensate` is tuned on sits at 0.43
        let wanted = compensate(key * (0.43 / 0.18));
        let ceiling = self.linear[HIGHLIGHT] / high;
        let target = wanted.min(ceiling.max(0.5 * wanted)).max(GAIN[0]);
        let stops = (target / current).log2();
        let tau = if stops < 0. { CLOSE_S } else { OPEN_S };
        current * (stops * (1. - (-dt / tau).exp())).exp2()
    }

    pub(super) fn update(&self, rgb: &Image, applied: f64, current: f64) -> f64 {
        if let Some((dt, flash)) = &self.cinematic {
            return self.update_cinematic(rgb, applied, current, *dt, flash);
        }
        // [r, g, b] pixel counts per code, over every pixel for the same reason as in `update_cinematic`
        let mut hist = [[0u32; 3]; 256];
        let pixels = rgb.rgb.as_chunks::<3>().0;
        for px in pixels {
            for (i, &code) in px.iter().enumerate() {
                hist[usize::from(code)][i] += 1;
            }
        }
        let sum: f64 = hist
            .iter()
            .zip(&self.linear)
            .map(|(n, light)| {
                let [r, g, b] = n.map(f64::from);
                light * (0.24 * r + 0.68 * g + 0.08 * b)
            })
            .sum();
        let mean = sum / pixels.len().max(1) as f64 / applied;
        current + self.blend * (compensate(mean) - current)
    }
}

/// Meter weights from I13 slot bytes (bits 0-4): listed actor slot k (1..=29) weighs `SUBJECT_WEIGHT` when
/// `subject[k - 1]`, else `SET_WEIGHT`; an actor without a slot (31) `SET_WEIGHT`; no actor (0) and opaque non-actor
/// geometry (30) are not pooled.
#[cfg(test)]
fn slot_weights(slots: &[u8], subject: &[bool]) -> Vec<u8> {
    const SUBJECT_WEIGHT: u8 = 3;
    const SET_WEIGHT: u8 = 1;
    slots
        .iter()
        .map(|&s| match s & 31 {
            0 | 30 => 0,
            31 => SET_WEIGHT,
            k if subject.get(usize::from(k) - 1) == Some(&true) => SUBJECT_WEIGHT,
            _ => SET_WEIGHT,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    fn grey_image(v: u8, n: usize) -> Image {
        Image {
            w: n,
            h: 1,
            rgb: vec![v; 3 * n],
        }
    }

    #[test]
    fn photo_neutrals_are_bounded_and_chromatic_pixels_abstain() {
        let sample = |rgb: [u8; 3]| {
            Probe::read(
                &Image {
                    w: 1,
                    h: 1,
                    rgb: rgb.to_vec(),
                },
                None,
            )
            .unwrap()
            .balance
        };
        assert_eq!(sample([228, 40, 15]), [1.; 3]);
        assert_eq!(sample([0; 3]), [1.; 3]);
        assert_eq!(sample([127; 3]), [1.; 3]);
        let gain = sample([150, 142, 126]);
        assert!(gain[0] < 1. && gain[2] > 1.);
        assert!(gain.iter().all(|x| x.log2().abs() <= 0.10001));
    }

    #[test]
    fn photo_tail_feedback_respects_subject_band() {
        let film = Film::new(&parse(br#"{"pbr":true,"tonemap":true}"#).unwrap(), 8, 1).unwrap();
        let gain = |codes: &[u8], y| {
            Probe::read(&strip(codes), None)
                .unwrap()
                .protect(y, [0.33, 0.65], &film)
        };
        assert!(gain(&[0, 128, 128], 0.5) > 1.);
        assert!(gain(&[255, 128, 128], 0.5) < 1.);
        assert_eq!(gain(&[255, 128, 128], 0.33), 1.);
        assert_eq!(gain(&[0, 128, 255], 0.5), 1.);
    }

    #[test]
    fn temporal_gain_rises_in_darkness_and_falls_in_light() {
        let film = Film::new(&parse(br#"{"pbr":true,"tonemap":true}"#).unwrap(), 8, 1).unwrap();
        let meter = Temporal::new(&film, 24.);
        assert!((1.01..1.08).contains(&meter.update(&grey_image(0, 8), 1., 1.)));
        assert!((0.95..1.).contains(&meter.update(&grey_image(255, 8), 1., 1.)));
    }

    fn cinematic(fps: f64) -> Temporal {
        let mut film = Film::new(&parse(br#"{"pbr":true,"tonemap":true}"#).unwrap(), 8, 1).unwrap();
        film.cinematic = true;
        Temporal::new(&film, fps)
    }

    /// One grey row in which each of `codes` covers the same number of pixels.
    fn strip(codes: &[u8]) -> Image {
        Image {
            w: 4 * codes.len(),
            h: 1,
            rgb: codes.iter().flat_map(|&v| [v; 12]).collect(),
        }
    }

    #[test]
    fn temporal_metering_does_not_depend_on_the_phase_of_fine_bars() {
        let film = Film::new(&parse(br#"{"pbr":true,"tonemap":true}"#).unwrap(), 8, 1).unwrap();
        // a fresh meter per image: the flash guard remembers the last frame
        let gains = |image: &Image| {
            [cinematic(24.), Temporal::new(&film, 24.)].map(|meter| meter.update(image, 1., 1.))
        };
        // a quarter of the pixels is bright, wherever the bars are
        let expected = gains(&strip(&[200, 40, 40, 40]));
        assert_ne!(expected, gains(&strip(&[40; 4])));
        for phase in 0..4 {
            for vertical in [true, false] {
                let rgb = (0..16 * 16)
                    .flat_map(|i| {
                        let across = if vertical { i % 16 } else { i / 16 };
                        [if across % 4 == phase { 200 } else { 40 }; 3]
                    })
                    .collect();
                let bars = Image { w: 16, h: 16, rgb };
                for (gain, expected) in gains(&bars).into_iter().zip(expected) {
                    assert!(
                        (gain - expected).abs() < 1e-9,
                        "vertical {vertical}, phase {phase}: {gain} {expected}"
                    );
                }
            }
        }
    }

    #[test]
    fn cinematic_metering_ignores_black_bars_and_holds_on_black() {
        let bare = cinematic(24.).update(&strip(&[40, 50, 60, 70]), 1., 1.);
        let barred = cinematic(24.).update(&strip(&[0, 0, 40, 50, 60, 70, 0, 0]), 1., 1.);
        assert!(bare > 1. && barred == bare, "{bare} {barred}");
        assert_eq!(cinematic(24.).update(&grey_image(0, 8), 1., 1.), 1.);
    }

    #[test]
    fn cinematic_metering_skips_a_flash_and_adapts_when_the_light_stays() {
        let meter = cinematic(24.);
        let gain = meter.update(&grey_image(60, 8), 1., 1.);
        assert_eq!(meter.update(&grey_image(255, 8), gain, gain), gain);
        let stayed = (0..12).fold(gain, |g, _| meter.update(&grey_image(255, 8), g, g));
        assert!(stayed < gain, "{stayed} {gain}");
    }

    #[test]
    fn cinematic_metering_gives_up_gain_for_clipped_highlights() {
        let mut codes = [60u8; 20];
        let plain = cinematic(24.).update(&strip(&codes), 1., 1.);
        codes[18..].fill(255);
        let lamps = cinematic(24.).update(&strip(&codes), 1., 1.);
        assert!(plain > 1. && lamps < plain, "{lamps} {plain}");
    }

    #[test]
    fn cinematic_adaptation_runs_on_seconds_not_frames() {
        let run = |fps: f64, frames: usize| {
            let meter = cinematic(fps);
            (0..frames).fold(1., |gain, _| meter.update(&grey_image(60, 8), 1., gain))
        };
        let (slow, fast) = (run(24., 24), run(48., 48));
        assert!(slow > 1. && (slow - fast).abs() < 1e-9, "{slow} {fast}");
    }

    #[test]
    fn a_dark_subject_is_lifted_to_the_band_edge_and_a_good_one_is_left_alone() {
        let film = Film::new(&parse(br#"{"quality":"balanced"}"#).unwrap(), 8, 1).unwrap();
        let (gain, [y, after]) = meter(&grey_image(30, 8), &[1; 8], [0.33, 0.65], &film).unwrap();
        assert!(gain > 1., "{gain}");
        assert!((y - 30. / 255.).abs() < 1e-3);
        assert!((after - 0.33).abs() < 0.005, "{after}");
        let (gain, [_, after]) = meter(&grey_image(250, 8), &[1; 8], [0.33, 0.65], &film).unwrap();
        assert!(gain < 1. && (after - 0.65).abs() < 0.005, "{gain} {after}");
        assert!(meter(&grey_image(128, 8), &[1; 8], [0.33, 0.65], &film).is_none());
        assert!(meter(&grey_image(30, 8), &[0; 8], [0.33, 0.65], &film).is_none());
        // the legacy path scales the display-encoded colour: the gain is the display ratio
        let legacy = Film::new(&parse(br#"{"pbr":false}"#).unwrap(), 8, 1).unwrap();
        let (gain, [_, after]) = meter(&grey_image(30, 8), &[1; 8], [0.33, 0.65], &legacy).unwrap();
        assert!(
            (gain - 0.33 * 255. / 30.).abs() < 1e-9 && after == 0.33,
            "{gain} {after}"
        );
    }

    #[test]
    fn the_weighted_median_follows_the_heavier_pixels() {
        let film = Film::new(&parse(br#"{"quality":"balanced"}"#).unwrap(), 4, 1).unwrap();
        let img = Image {
            w: 4,
            h: 1,
            rgb: [20u8, 20, 240, 240].iter().flat_map(|&v| [v; 3]).collect(),
        };
        let (_, [dark, _]) = meter(
            &img,
            &slot_weights(&[1, 1, 2, 0], &[true, false]),
            [0.33, 0.65],
            &film,
        )
        .unwrap();
        assert!(dark < 0.1, "subjects weigh 3: {dark}");
        assert_eq!(
            slot_weights(&[0, 30, 31, 1, 2, 3], &[true, false]),
            [0, 0, 1, 3, 1, 1]
        );
    }
}
