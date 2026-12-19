//! Rates how securely a closed hand holds a prop, to rank candidate hands.
use super::{Finger, SAMPLES, SKIN};
use crate::math::*;

/// Share of the squeeze that friction turns into lift.
const FRICTION: f64 = 0.6;
/// Touching digits beyond this add nothing.
const FULL: f64 = 5.;
/// Weights of opposition, support, leverage and contact count; they sum to one.
const WEIGHTS: [f64; 4] = [0.35, 0.3, 0.2, 0.15];

/// 0 without contact, at most 1. `digits` hold the closed pose, `gravity` may have any length.
// shortcut: contact reach comes from digit length, pass the skin radius for heavily padded rigs.
#[cfg(test)]
pub(super) fn score(
    digits: &[Finger],
    probe: &impl Fn(V) -> (f64, V),
    centre: V,
    gravity: V,
) -> f64 {
    rate_contacts(digits.iter(), probe, centre, gravity)
}
pub(super) fn rate_contacts<'a>(
    digits: impl Iterator<Item = &'a Finger>,
    probe: &impl Fn(V) -> (f64, V),
    centre: V,
    gravity: V,
) -> f64 {
    let down = gravity.unit();
    // fingers, then thumb: contacts, summed normals, summed offsets and squared offsets
    let mut groups = [(0_f64, V::default(), V::default(), 0_f64); 2];
    let (mut touching, mut bearing, mut pad) = (0_f64, 0_f64, 0_f64);
    for f in digits {
        let len: f64 = f.pts.windows(2).map(|s| (s[1] - s[0]).len()).sum();
        let group = &mut groups[usize::from(f.thumb)];
        let before = group.0;
        for s in f.pts.windows(2) {
            let nearest = (1..=SAMPLES)
                .map(|k| s[0].lerp(s[1], k as f64 / SAMPLES as f64))
                .map(|p| (p, probe(p)))
                .min_by(|a, b| a.1.0.total_cmp(&b.1.0))
                // a phalanx deep inside the prop holds nothing
                .filter(|(_, (d, _))| d.abs() < 2. * SKIN * len);
            if let Some((p, (d, out))) = nearest {
                let at = p - out * d - centre;
                group.0 += 1.;
                group.1 = group.1 + out;
                group.2 = group.2 + at;
                group.3 += at.dot(at);
                bearing = bearing.max(out.dot(down));
            }
        }
        if group.0 > before {
            touching += 1.;
            pad += SKIN * len;
        }
    }
    if touching == 0. {
        return 0.;
    }

    // one thumb presses as hard as all the fingers together
    let used = groups.iter().filter(|g| g.0 > 0.).count() as f64;
    let (mut push, mut hold, mut square) = (V::default(), V::default(), 0.);
    for g in groups.iter().filter(|g| g.0 > 0.) {
        let share = 1. / (g.0 * used);
        push = push + g.1 * share;
        hold = hold + g.2 * share;
        square += g.3 * share;
    }
    let opposition = (1. - push.len()).max(0.);
    let support = bearing + (1. - bearing) * FRICTION * opposition;
    // the weight turns the prop about the hold; widely spread contacts resist it
    let arm = hold.cross(down).len();
    let spread = (square - hold.dot(hold)).max(0.).sqrt() + pad / touching;
    let leverage = spread / (spread + arm);
    let count = (touching / FULL).min(1.);

    [opposition, support, leverage, count]
        .iter()
        .zip(WEIGHTS)
        .map(|(term, weight)| term * weight)
        .sum::<f64>()
        .clamp(0., 1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOWN: V = V(0., -9.81, 0.);
    const SIDEWAYS: V = V(0., 0., -9.81);

    /// A straight digit along X, `y` above the middle of the card.
    fn digit(y: f64, z: f64, thumb: bool) -> Finger {
        Finger {
            joints: vec![0, 1, 2],
            pts: [-0.04, 0., 0.02, 0.04].map(|x| V(x, y, z)).to_vec(),
            thumb,
        }
    }
    /// A wide card, 4 mm thick.
    fn card(p: V) -> (f64, V) {
        (p.1.abs() - 0.002, V(0., p.1.signum(), 0.))
    }
    fn rate(digits: &[Finger], centre: V, gravity: V) -> f64 {
        score(digits, &card, centre, gravity)
    }

    #[test]
    fn a_pinch_beats_two_digits_on_one_face() {
        let pinch = [digit(0.01, 0., false), digit(-0.01, 0., true)];
        let flat = [digit(0.01, 0., false), digit(0.01, 0., true)];
        let at = V::default();
        assert!(rate(&pinch, at, SIDEWAYS) > rate(&flat, at, SIDEWAYS));
    }

    #[test]
    fn carrying_from_below_beats_resting_on_top() {
        let at = V::default();
        let below = rate(&[digit(-0.01, 0., false)], at, DOWN);
        assert!(below > rate(&[digit(0.01, 0., false)], at, DOWN));
    }

    #[test]
    fn another_touching_finger_helps() {
        let two = [digit(0.01, 0., false), digit(-0.01, 0., true)];
        let three = [
            digit(0.01, 0., false),
            digit(0.01, 0.02, false),
            digit(-0.01, 0., true),
        ];
        let at = V::default();
        assert!(rate(&three, at, SIDEWAYS) > rate(&two, at, SIDEWAYS));
    }

    #[test]
    fn a_weight_far_from_the_hold_is_less_stable() {
        let hand = [digit(0.01, 0., false), digit(-0.01, 0., true)];
        assert!(rate(&hand, V::default(), DOWN) > rate(&hand, V(0.3, 0., 0.), DOWN));
    }

    #[test]
    fn a_hand_without_contact_scores_zero() {
        assert_eq!(rate(&[], V::default(), DOWN), 0.);
        assert_eq!(rate(&[digit(1., 0., false)], V::default(), DOWN), 0.);
        let buried = |_: V| (-1., V::Y);
        let hand = [digit(0., 0., false)];
        assert_eq!(score(&hand, &buried, V::default(), DOWN), 0.);
    }

    #[test]
    fn the_score_is_normalized_for_any_gravity() {
        let hand = [digit(0.01, 0., false), digit(-0.01, 0., true)];
        for gravity in [DOWN, DOWN * 100., SIDEWAYS, V::default()] {
            let s = rate(&hand, V(0.1, 0., 0.), gravity);
            assert!(s > 0. && s <= 1., "{s}");
        }
    }
}
