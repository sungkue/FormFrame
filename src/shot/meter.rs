//! Auto exposure (w3l 2.3, PLAN I10): one exposure gain per shot, from the median display luma of the subject's
//! pixels on one frame, solved through the film's own display curve.
use crate::{film::Film, image::Image};

/// Rec.709 luma weights on the sRGB-encoded channels: the display luma the band is stated in.
const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];
/// The gain is searched in 2^-4 ..= 2^4.
const MAX_STOPS: f64 = 4.0;
/// Pixel weights of the slot pool: subject actors outweigh set pieces, so a bright wall does not set the exposure.
const SUBJECT_WEIGHT: u8 = 3;
const SET_WEIGHT: u8 = 1;

/// The exposure gain that brings the weighted median display luma Y (0..1) of `rgb` into `band`. `weight` holds one
/// weight per pixel (0 = not pooled): the readback `hero_mask` as is, or `slot_weights`. The gain puts Y on the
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
    for (px, &w) in rgb.rgb.chunks_exact(3).zip(weight) {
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
    let y = median as f64 / 255.;
    let edge = if y < band[0] {
        band[0]
    } else if y > band[1] {
        band[1]
    } else {
        return None;
    };
    let grey = |target: f64| {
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
    };
    let scene = |display: f64| if film.pbr { grey(display) } else { display };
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

/// Meter weights from I13 slot bytes (bits 0-4): listed actor slot k (1..=29) weighs `SUBJECT_WEIGHT` when
/// `subject[k - 1]`, else `SET_WEIGHT`; an actor without a slot (31) `SET_WEIGHT`; no actor (0) and opaque non-actor
/// geometry (30) are not pooled.
pub(super) fn slot_weights(slots: &[u8], subject: &[bool]) -> Vec<u8> {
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
