//! Searches thumb poses whose pad presses against the fingers already resting on the prop.
use super::{CURLED, Finger, SAMPLES, SKIN, THUMB_FLEX, axis};
use crate::math::*;

/// Largest turn of the thumb base and its grid step, in degrees.
const SWING: f64 = 60.;
const SWING_STEP: f64 = 15.;
const AROUND: usize = 8;
/// Turns about the thumb's own length, so a flat-bind pad can face the fingers.
const ROLLS: [f64; 3] = [0., -30., 30.];
/// Widest gap left to the prop, in thumb lengths, when no pose touches it.
const NEAR: f64 = 0.25;
const FLEX_STEP: f64 = 5.;
const REFINE: usize = 8;
/// Least mean opposition (cosine) to the finger contacts; below it the thumb keeps its pose.
const OPPOSED: f64 = 0.3;

/// Points along every phalanx with the phalanx index, leaving out the root.
fn samples(pts: &[V]) -> impl Iterator<Item = (usize, V)> + '_ {
    pts.windows(2).enumerate().flat_map(|(i, s)| {
        (1..=SAMPLES).map(move |k| (i, s[0].lerp(s[1], k as f64 / SAMPLES as f64)))
    })
}

/// One (axis, degrees) per joint, axes in the world frame before any of these turns, so joint
/// `i` ends up turned by `A0 * A1 * .. * Ai`. `others` must hold the fingers after they closed.
// shortcut: roll is a coarse symmetric guess, derive it from pad normals once rigs carry them.
pub(super) fn oppose(
    f: &Finger,
    others: &[Finger],
    (centre, gravity): (V, V),
    probe: &impl Fn(V) -> (f64, V),
    radius: f64,
) -> Option<Vec<(V, f64)>> {
    let (pts, n) = (&f.pts, f.joints.len());
    let seg: Vec<V> = pts.windows(2).map(|s| s[1] - s[0]).collect();
    let len: f64 = seg.iter().map(|s| s.len()).sum();
    let clearance = probe(pts[0]).0;
    if n < 2 || len < 1e-6 || clearance <= 0. {
        return None;
    }
    let gap = (clearance * 0.999).min((SKIN * len).max(radius));
    if clearance > len * (1. + NEAR) + gap {
        return None;
    }

    let contacts = others;
    let others: Vec<&Finger> = others.iter().filter(|o| !o.thumb).collect();
    // surface point and outward normal where each finger rests on the prop
    let holds: Vec<(V, V)> = others
        .iter()
        .filter_map(|o| {
            samples(&o.pts)
                .map(|(_, p)| (p, probe(p)))
                .min_by(|a, b| a.1.0.total_cmp(&b.1.0))
        })
        .filter(|(_, (d, _))| *d < 2. * (SKIN * len).max(radius))
        .map(|(p, (d, out))| (p - out * d, out))
        .collect();
    if holds.is_empty() {
        return None;
    }
    let share = 1. / holds.len() as f64;
    let hold = holds.iter().fold(V::default(), |s, h| s + h.0 * share);
    let fingers: Vec<V> = others
        .iter()
        .flat_map(|o| samples(&o.pts).map(|(_, p)| p))
        .collect();

    // a bent thumb shows its own hinge; a straight one flexes toward the finger contacts
    let dir = (pts[n] - pts[0]).unit();
    let bend = |a: V, b: V| a.cross(b).len().atan2(a.dot(b)).to_degrees();
    let raw = if bend(seg[0], seg[n - 1]) > CURLED {
        seg[0].unit().cross(seg[n - 1].unit())
    } else {
        dir.cross((hold - pts[0].lerp(pts[n], 0.5)).unit())
    };
    let raw = raw - dir * raw.dot(dir);
    if raw.len() < 0.1 {
        return None;
    }
    let hinge = raw.unit();
    let side = dir.cross(hinge);

    // joints past the base neither bend backwards nor beyond the limit
    let now: Vec<f64> = seg
        .windows(2)
        .map(|s| {
            s[0].cross(s[1])
                .dot(hinge)
                .atan2(s[0].dot(s[1]))
                .to_degrees()
        })
        .collect();
    let flex = |i: usize, t: f64| t.clamp(-now[i - 1].max(0.), (THUMB_FLEX - now[i - 1]).max(0.));
    let chain = |base: Q, t: f64| {
        let (mut p, mut total) = (pts[0], 0.);
        let mut out = Vec::with_capacity(seg.len() + 1);
        out.push(p);
        for (i, &s) in seg.iter().enumerate() {
            if i > 0 {
                total += flex(i, t);
            }
            p = p + (base * axis(hinge, total)).rot(s);
            out.push(p);
        }
        out
    };
    let touches = |base: Q, t: f64| samples(&chain(base, t)).any(|(_, p)| probe(p).0 < gap);

    let open = -now.iter().fold(0., |a: f64, &b| a.max(b));
    let swings = (1..=(SWING / SWING_STEP) as usize).flat_map(|k| {
        (0..AROUND).map(move |j| {
            let (s, c) = (std::f64::consts::TAU * j as f64 / AROUND as f64).sin_cos();
            (hinge * c + side * s, SWING_STEP * k as f64)
        })
    });
    let mut best: Option<(f64, Vec<(V, f64)>)> = None;
    let bases = std::iter::once((hinge, 0.))
        .chain(swings)
        .flat_map(|(swing, deg)| ROLLS.map(|roll| (swing, deg, roll)));
    for (swing, deg, roll) in bases {
        let effort = 0.2 * deg / SWING + 0.1 * roll.abs() / 30.;
        // even perfect opposition could not beat the pose already found
        if best.as_ref().is_some_and(|b| b.0 >= 2.25 - effort) {
            continue;
        }
        let base = axis(swing, deg) * axis(dir, roll);
        if touches(base, open) {
            continue;
        }
        let steps = || {
            (1i32..)
                .map(|k| open + FLEX_STEP * f64::from(k))
                .take_while(|&t| t <= THUMB_FLEX)
        };
        let hit = steps().find(|&t| touches(base, t));
        let t = if let Some(mut hit) = hit {
            let mut t = hit - FLEX_STEP;
            for _ in 0..REFINE {
                let mid = (t + hit) * 0.5;
                if touches(base, mid) {
                    hit = mid;
                } else {
                    t = mid;
                }
            }
            t
        } else if best.as_ref().is_some_and(|b| b.0 > -1.) {
            // a touching pose exists, so a near miss cannot win
            continue;
        } else {
            let tip_gap = |t: f64| probe(chain(base, t)[n]).0;
            let Some((_, t)) = steps()
                .map(|t| (tip_gap(t), t))
                .min_by(|a, b| a.0.total_cmp(&b.0))
            else {
                continue;
            };
            t
        };
        let posed = chain(base, t);
        let Some((bone, at, (d, out))) = samples(&posed)
            .map(|(i, p)| (i, p, probe(p)))
            .min_by(|a, b| a.2.0.total_cmp(&b.2.0))
        else {
            continue;
        };
        let opposed = -holds.iter().map(|h| h.1.dot(out)).sum::<f64>() * share;
        let blocked = samples(&posed)
            .filter(|s| s.0 > 0)
            .any(|(_, p)| fingers.iter().any(|&q| (p - q).len() < 1.5 * gap));
        // only the pad, on a side the fingers do not cover, makes a readable pinch
        if bone + 1 < n || opposed < OPPOSED || blocked {
            continue;
        }
        let contact = at - out * d;
        let short = (d - gap).max(0.) / len;
        // the fingers must press from across the prop, not from the thumb's own side
        if (hold - contact).dot(out) >= 0. || (hit.is_none() && short > NEAR) {
            continue;
        }
        // how far the squeeze line passes from a point, in thumb lengths
        let miss = |p: V| ((p - contact).cross(out).len() / len).min(1.);
        // any touching pose scores above -1 and any near miss below it
        let apart = if hit.is_none() { 4. + 4. * short } else { 0. };

        let base_score = 2. * opposed - 0.5 * miss(hold) - 0.1 * miss(centre) - effort - apart;
        if best.as_ref().is_some_and(|b| b.0 >= base_score + 0.25) {
            continue;
        }
        let thumb = Finger {
            thumb: true,
            pts: posed,
            joints: Vec::new(),
        };

        let quality = super::stability::rate_contacts(
            contacts.iter().chain(std::iter::once(&thumb)),
            probe,
            centre,
            gravity,
        );
        let score = base_score + 0.25 * quality;
        if best.as_ref().is_none_or(|b| score > b.0) {
            // swing and roll are perpendicular and small, so `base.1` stays positive
            let turn = 2. * base.0.len().atan2(base.1).to_degrees();
            let root = if turn > 1e-6 { base.0.unit() } else { hinge };
            let turns = std::iter::once((root, turn))
                .chain((1..n).map(|i| (hinge, flex(i, t))))
                .collect();
            best = Some((score, turns));
        }
    }
    best.map(|b| b.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finger(pts: [V; 4], thumb: bool) -> Finger {
        Finger {
            joints: vec![0, 1, 2],
            pts: pts.to_vec(),
            thumb,
        }
    }

    /// A thumb under a 2 mm card and an index finger `lift` above its usual contact.
    fn pinch(lift: f64) -> (Finger, Option<Vec<(V, f64)>>) {
        let thumb = finger(
            [
                V(0.02, -0.03, 0.01),
                V(0.05, -0.035, 0.01),
                V(0.075, -0.035, 0.01),
                V(0.095, -0.035, 0.01),
            ],
            true,
        );
        let index = finger(
            [
                V(0.04, 0.03 + lift, 0.),
                V(0.07, 0.02 + lift, 0.),
                V(0.09, 0.012 + lift, 0.),
                V(0.11, 0.009 + lift, 0.),
            ],
            false,
        );
        let turns = oppose(&thumb, &[index], (V(0.1, 0., 0.), -V::Y), &card, 0.008);
        (thumb, turns)
    }
    fn card(p: V) -> (f64, V) {
        (p.1.abs() - 0.001, V(0., p.1.signum(), 0.))
    }

    #[test]
    fn the_thumb_pad_meets_the_far_side_of_a_card() {
        let (thumb, turns) = pinch(0.);
        let turns = turns.expect("a pinch exists");
        assert_eq!(turns.len(), 3);
        let (mut p, mut q) = (thumb.pts[0], Q::default());
        for (s, &(a, deg)) in thumb.pts.windows(2).zip(&turns) {
            q = q * axis(a, deg);
            p = p + q.rot(s[1] - s[0]);
        }
        let (gap, out) = card(p);
        assert!(out.1 < 0. && (0.007..0.012).contains(&gap), "gap {gap}");
    }

    #[test]
    fn a_thumb_too_short_to_touch_still_reaches_for_the_far_side() {
        let thumb = finger(
            [
                V(0.02, -0.09, 0.01),
                V(0.05, -0.095, 0.01),
                V(0.075, -0.095, 0.01),
                V(0.095, -0.095, 0.01),
            ],
            true,
        );
        let index = finger(
            [
                V(0.04, 0.03, 0.),
                V(0.07, 0.02, 0.),
                V(0.09, 0.012, 0.),
                V(0.11, 0.009, 0.),
            ],
            false,
        );
        let turns = oppose(&thumb, &[index], (V(0.1, 0., 0.), -V::Y), &card, 0.008)
            .expect("a near pose exists");
        let (mut p, mut q) = (thumb.pts[0], Q::default());
        for (s, &(a, deg)) in thumb.pts.windows(2).zip(&turns) {
            q = q * axis(a, deg);
            p = p + q.rot(s[1] - s[0]);
        }
        let (gap, out) = card(p);
        assert!(out.1 < 0. && (0.008..0.03).contains(&gap), "gap {gap}");
    }

    #[test]
    fn no_finger_contact_means_no_thumb_turn() {
        assert!(pinch(0.05).1.is_none());
    }
}
