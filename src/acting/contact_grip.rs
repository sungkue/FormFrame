//! Bake a rigid grasp in hand space, closing the digits before the opposing thumb.
#[path = "contact_grip_separation.rs"]
mod separation;
#[path = "contact_grip_stability.rs"]
mod stability;
#[path = "contact_grip_thumb.rs"]
mod thumb;
use crate::{body::Body, kinematics::axis, math::*, model::Model};

/// Finger radius as a share of its length.
const SKIN: f64 = 0.1;
/// Distal phalanx length over the previous one, for rigs without a fingertip node.
const TIP: f64 = 0.8;
/// Sweep step in degrees; bisection refines the step that touches.
const STEP: f64 = 3.;
const REFINE: usize = 10;
/// How far a knuckle may open to free a finger that starts inside the prop.
const OPEN: f64 = 40.;
const FLEX: f64 = 95.;
const THUMB_FLEX: f64 = 60.;
/// A finger bent more than this already shows which way it flexes.
const CURLED: f64 = 15.;
/// Contact samples per phalanx.
const SAMPLES: usize = 4;

struct Prop {
    sphere: bool,
    centre: V,
    half: V,
    axes: [V; 3],
}

impl Prop {
    /// Signed distance to the surface and the outward direction there.
    fn probe(&self, p: V) -> (f64, V) {
        let d = p - self.centre;
        if self.sphere {
            return (d.len() - self.half.0, d.unit());
        }
        let local = [
            d.dot(self.axes[0]),
            d.dot(self.axes[1]),
            d.dot(self.axes[2]),
        ];
        let half = self.half.a();
        let over = [
            local[0].abs() - half[0],
            local[1].abs() - half[1],
            local[2].abs() - half[2],
        ];
        let face = |i: usize| self.axes[i] * local[i].signum();
        let out = face(0) * over[0].max(0.) + face(1) * over[1].max(0.) + face(2) * over[2].max(0.);
        let len = out.len();
        if len > 0. {
            return (len, out * (1. / len.max(1e-15)));
        }
        let i = (0..3)
            .max_by(|&a, &b| over[a].total_cmp(&over[b]))
            .unwrap_or(0);
        (over[i], face(i))
    }
}

/// `pts` holds the world position of every joint, then the fingertip.
struct Finger {
    joints: Vec<usize>,
    pts: Vec<V>,
    thumb: bool,
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn grasp(
    m: &Model,
    body: &Body,
    pose: &mut [Tr],
    side: usize,
    centre: V,
    half: V,
    axes: [V; 3],
    weight: f64,
    sphere: bool,
) {
    grasp_parts(
        m,
        body,
        pose,
        side,
        centre,
        half,
        axes,
        weight,
        sphere,
        &[],
        (centre, -V::Y),
        |_| 0.,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn grasp_parts(
    m: &Model,
    body: &Body,
    pose: &mut [Tr],
    side: usize,
    centre: V,
    half: V,
    axes: [V; 3],
    weight: f64,
    sphere: bool,
    parts: &[(V, V, [V; 3])],
    load: (V, V),
    radius: impl Fn(usize) -> f64,
) -> f64 {
    if pose.len() != m.parent.len() || weight.is_nan() || weight <= 0. {
        return f64::INFINITY;
    }
    let prop = Prop {
        centre,
        half,
        axes,
        sphere,
    };
    // Per-primitive boxes leave open space between the pieces of a rigid prop.
    let probe = |point: V| {
        parts
            .iter()
            .map(|&(centre, half, axes)| {
                Prop {
                    centre,
                    half,
                    axes,
                    sphere: false,
                }
                .probe(point)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or_else(|| prop.probe(point))
    };
    let w = m.world(pose);
    let hand = fingers(m, body, side, &w);
    let knuckles: Vec<V> = hand.iter().filter(|f| !f.thumb).map(|f| f.pts[0]).collect();
    let anchor = (!parts.is_empty() && probe(centre).0 < 0.).then_some(centre);
    let mut closed = Vec::new();
    for f in hand
        .iter()
        .filter(|f| !f.thumb)
        .chain(hand.iter().filter(|f| f.thumb))
    {
        let r = radius(f.joints[0]);
        if r.is_nan() {
            continue;
        }
        // fingers hinge about the knuckle line; the thumb, or a lone finger, straight at the prop
        let across = knuckles
            .iter()
            .filter(|_| !f.thumb)
            .map(|&k| k - f.pts[0])
            .max_by(|a, b| a.len().total_cmp(&b.len()))
            .filter(|v| v.len() > 1e-6);
        let opposition = if f.thumb {
            thumb::oppose(f, &closed, load, &probe, r)
        } else {
            None
        };
        let turns = opposition.or_else(|| {
            close(&probe, f, across, if f.thumb { None } else { anchor }, r)
                .map(|(axis, angles)| angles.into_iter().map(|a| (axis, a)).collect())
        });
        let mut pts = f.pts.clone();
        if let Some(turns) = turns {
            // Neighbouring roots bound the usable radius even on padded rigs.
            let project = |fraction: f64, pts: &mut [V]| {
                let mut q = Q::default();
                for (i, &(ax, a)) in turns.iter().enumerate() {
                    q = q * axis(ax, a * fraction);
                    pts[i + 1] = pts[i] + q.rot(f.pts[i + 1] - f.pts[i]);
                }
                closed.iter().any(|o| {
                    let width = (f.pts[0] - o.pts[0]).len();
                    let sum = (r + radius(o.joints[0])).min(width);
                    separation::overlap(pts, sum, &o.pts, 0.)
                        > separation::overlap(&f.pts, sum, &o.pts, 0.) + 1e-7
                })
            };
            let mut fraction = 1.;
            if project(1., &mut pts) {
                let (mut low, mut high) = (0., 1.);
                for _ in 0..REFINE {
                    let mid = (low + high) * 0.5;
                    if project(mid, &mut pts) {
                        high = mid;
                    } else {
                        low = mid;
                    }
                }
                fraction = low;
                project(low, &mut pts);
            }
            if fraction > 0. {
                for (&bone, &(hinge, deg)) in f.joints.iter().zip(&turns) {
                    // winding: a mirrored parent reverses the turn
                    let local = m.parent[bone]
                        .map_or(hinge, |p| (w[p].inv_dir(hinge) * w[p].winding()).unit());
                    pose[bone].q =
                        (axis(local, deg * fraction * weight.min(1.)) * pose[bone].q).unit();
                }
            }
        }
        closed.push(Finger {
            joints: f.joints.clone(),
            pts,
            thumb: f.thumb,
        });
    }
    knuckles
        .into_iter()
        .map(|p| probe(p).0)
        .fold(f64::INFINITY, f64::min)
}

/// The finger chains under the hand of `side`, in name order.
fn fingers(m: &Model, body: &Body, side: usize, w: &[M]) -> Vec<Finger> {
    let Some(hand) = body.arms.get(side).and_then(|l| l.as_ref()).map(|l| l.end) else {
        return vec![];
    };
    let prefix = if side == 0 { "left_" } else { "right_" };
    let under = |i: usize| std::iter::successors(m.parent[i], |&p| m.parent[p]).any(|p| p == hand);
    let bones: Vec<(usize, bool)> = body
        .fingers
        .iter()
        .map(|(key, &i)| (key, i, key.contains("thumb")))
        .filter(|&(key, i, thumb)| {
            key.starts_with(prefix)
                && (thumb || !key.contains("metacarpal"))
                && !body.helpers.contains(&i)
                && under(i)
        })
        .map(|(_, i, thumb)| (i, thumb))
        .collect();
    bones
        .iter()
        .filter(|root| !bones.iter().any(|b| m.parent[root.0] == Some(b.0)))
        .filter_map(|&(root, thumb)| {
            let mut joints: Vec<usize> = std::iter::successors(Some(root), |&tail| {
                bones
                    .iter()
                    .find(|b| m.parent[b.0] == Some(tail))
                    .map(|b| b.0)
            })
            .collect();
            let mut pts: Vec<V> = joints.iter().map(|&i| w[i].1).collect();
            if joints.len() > 3 {
                // a fourth bone marks the fingertip
                joints.pop();
            } else {
                let tail = *joints.last()?;
                let last = w[tail].1;
                let tip = (0..w.len())
                    .find(|&i| {
                        m.parent[i] == Some(tail)
                            && !body.helpers.contains(&i)
                            && (w[i].1 - last).len() > 1e-6
                    })
                    .map(|i| w[i].1)
                    .or_else(|| {
                        if pts.len() < 2 {
                            return None;
                        }
                        // Infer the missing tip once in bind space, then follow distal flexion.
                        let bind = m.rest[tail].mat();
                        Some(w[tail].pt(bind.inv_dir(bind.1) * TIP))
                    })?;
                pts.push(tip);
            }
            Some(Finger { joints, pts, thumb })
        })
        .collect()
}

/// The world hinge and each joint's turn in degrees. All joints flex together; a phalanx that
/// touches stops itself and the joints before it, and the rest keep wrapping.
fn close(
    probe: &impl Fn(V) -> (f64, V),
    f: &Finger,
    across: Option<V>,
    anchor: Option<V>,
    radius: f64,
) -> Option<(V, Vec<f64>)> {
    let (pts, n) = (&f.pts, f.joints.len());
    let (root, tip) = (pts[0], pts[n]);
    let len: f64 = pts.windows(2).map(|s| (s[1] - s[0]).len()).sum();
    let clearance = probe(root).0;
    if clearance <= 0. || len < 1e-6 {
        return None;
    }
    // a knuckle closer than the skin sets the gap, else a palm resting on the prop always touches
    let gap = (clearance * 0.999).min((SKIN * len).max(radius));

    let dir = (tip - root).unit();
    // A nearby rail may face away from the actual grasp surface.
    let mid = root.lerp(tip, 0.5);
    let toward = anchor.map_or_else(|| -probe(mid).1, |a| (a - mid).unit());
    let raw = across.unwrap_or_else(|| dir.cross(toward));
    let raw = (raw - dir * raw.dot(dir)).unit();
    let bend = |a: usize, b: usize, hinge: V| {
        let (u, v) = (pts[a + 1] - pts[a], pts[b + 1] - pts[b]);
        u.cross(v).dot(hinge).atan2(u.dot(v)).to_degrees()
    };
    let curl = bend(0, n - 1, raw);
    let sign = if curl.abs() > CURLED {
        curl
    } else {
        raw.cross(dir).dot(toward)
    };
    if sign.abs() < 0.1 {
        return None;
    }
    let hinge = raw * sign.signum();

    let limit = if f.thumb { THUMB_FLEX } else { FLEX };
    // joints past the knuckle neither bend backwards nor beyond the limit, counting their bend now
    let ranges: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            if i == 0 {
                (-OPEN, limit)
            } else {
                let now = bend(i - 1, i, hinge);
                (-now.max(0.), (limit - now).max(0.))
            }
        })
        .collect();
    let at = |angles: &[f64], first: usize, t: f64, i: usize| {
        if i < first {
            angles[i]
        } else {
            // one tendon drives both end joints: the distal one flexes about 2/3 as far
            let coupled = !f.thumb && i >= 2 && t > 0.;
            let turn = if coupled { t * 2. / 3. } else { t };
            turn.clamp(ranges[i].0, ranges[i].1)
        }
    };
    // The probe is a distance, so nothing can touch closer than `d` along the phalanx: skip that
    // far in open space and sample finely only near the surface, where thin parts hide.
    let near = |a: V, b: V| {
        let finest = 0.25 / SAMPLES as f64;
        let span = (b - a).len().max(1e-9);
        let (mut s, mut skip) = (0_f64, finest);
        while s < 1. {
            s = (s + skip).min(1.);
            let d = probe(a.lerp(b, s)).0 - gap;
            if d < 0. {
                return true;
            }
            skip = (d / span).max(finest);
        }
        false
    };
    // the first phalanx from `first` on that touches with the free joints at `t`
    let touch = |angles: &[f64], first: usize, t: f64| -> Option<usize> {
        let (mut p, mut total) = (root, 0.);
        for i in 0..n {
            total += at(angles, first, t, i);
            let next = p + axis(hinge, total).rot(pts[i + 1] - pts[i]);
            if i >= first && near(p, next) {
                return Some(i);
            }
            p = next;
        }
        None
    };

    let mut angles = vec![0.; n];
    let mut t = 0.;
    while touch(&angles, 0, t).is_some() {
        t -= STEP;
        if t < -OPEN {
            return None;
        }
    }
    let mut first = 0;
    while first < n {
        let Some(mut hit) = (1i32..)
            .map(|k| t + STEP * f64::from(k))
            .take_while(|&x| x <= limit)
            .find(|&x| touch(&angles, first, x).is_some())
        else {
            break;
        };
        t = hit - STEP;
        for _ in 0..REFINE {
            let mid = (t + hit) * 0.5;
            if touch(&angles, first, mid).is_some() {
                hit = mid;
            } else {
                t = mid;
            }
        }
        let stopped = touch(&angles, first, hit).map_or(n, |i| i + 1);
        angles = (0..n).map(|i| at(&angles, first, t, i)).collect();
        first = stopped;
    }
    (first > 0).then_some((hinge, angles))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        body::{Limb, Src},
        json::J,
    };

    const X: V = V(1., 0., 0.);
    const Z: V = V(0., 0., 1.);
    const AXES: [V; 3] = [X, V::Y, Z];

    /// Two flat hands with straight fingers along +X; the left one sits at the origin.
    fn hands() -> (Model, Body) {
        let nodes: [(&str, Option<usize>, V); 10] = [
            ("hand.L", None, V(0., 0., 0.)),
            ("index1.L", Some(0), V(0.08, 0., 0.)),
            ("index2.L", Some(1), V(0.12, 0., 0.)),
            ("index3.L", Some(2), V(0.145, 0., 0.)),
            ("middle1.L", Some(0), V(0.08, 0., 0.02)),
            ("middle2.L", Some(4), V(0.12, 0., 0.02)),
            ("middle3.L", Some(5), V(0.145, 0., 0.02)),
            ("hand.R", None, V(0., 0., 0.05)),
            ("index1.R", Some(7), V(0.08, 0., 0.05)),
            ("index2.R", Some(8), V(0.12, 0., 0.05)),
        ];
        let m = Model {
            deps: vec![],
            doc: J::Null,
            bin: vec![],
            names: nodes.iter().map(|n| n.0.to_string()).collect(),
            parent: nodes.iter().map(|n| n.1).collect(),
            order: (0..nodes.len()).collect(),
            rest: nodes
                .iter()
                .map(|n| Tr {
                    t: n.2 - n.1.map_or(V::default(), |p| nodes[p].2),
                    ..Default::default()
                })
                .collect(),
            meshes: vec![],
        };
        let arm = |end: usize| {
            Some(Limb {
                girdle: None,
                upper: None,
                lower: None,
                end,
                toe: None,
                src: Src::Names,
            })
        };
        let body = Body {
            arms: [arm(0), arm(7)],
            fingers: [
                ("left_index1", 1),
                ("left_index2", 2),
                ("left_index3", 3),
                ("left_middle1", 4),
                ("left_middle2", 5),
                ("left_middle3", 6),
                ("right_index1", 8),
                ("right_index2", 9),
            ]
            .into_iter()
            .map(|(k, i)| (k.to_string(), i))
            .collect(),
            ..Default::default()
        };
        (m, body)
    }

    /// A bar of half thickness `s` across the fingers, its top 15 mm under the knuckles.
    fn bar(s: f64) -> (V, V) {
        (V(0.09, -0.015 - s, 0.01), V(s, s, 0.1))
    }

    /// Smallest distance from the index finger's centre line to an axis-aligned box, 0 inside.
    fn index_gap(m: &Model, pose: &[Tr], (centre, half): (V, V)) -> f64 {
        let w = m.world(pose);
        let pts = [w[1].1, w[2].1, w[3].1, w[3].pt(V(0.02, 0., 0.))];
        pts.windows(2)
            .flat_map(|s| (0..=20).map(move |k| s[0].lerp(s[1], k as f64 / 20.)))
            .map(|p| {
                let d = p - centre;
                V(
                    (d.0.abs() - half.0).max(0.),
                    (d.1.abs() - half.1).max(0.),
                    (d.2.abs() - half.2).max(0.),
                )
                .len()
            })
            .fold(f64::INFINITY, f64::min)
    }

    fn deg(q: Q) -> f64 {
        2. * q.1.abs().min(1.).acos().to_degrees()
    }
    fn same(a: &[Tr], b: &[Tr]) -> bool {
        a.iter().zip(b).all(|(a, b)| a.q.dot(b.q).abs() > 1. - 1e-8)
    }

    #[test]
    fn fingers_reach_bars_of_any_size_without_entering_them() {
        let (m, body) = hands();
        for s in [0.01, 0.015, 0.03] {
            let mut pose = m.rest.clone();
            let (c, h) = bar(s);
            grasp(&m, &body, &mut pose, 0, c, h, AXES, 1., false);
            let gap = index_gap(&m, &pose, (c, h));
            assert!((0.005..0.0095).contains(&gap), "bar {s}: gap {gap}");
            assert!(same(&pose[..1], &m.rest[..1]), "the wrist stays");
            assert!(same(&pose[7..], &m.rest[7..]), "the other hand stays");
        }
    }

    #[test]
    fn inferred_tip_follows_the_distal_joint() {
        let (m, b) = hands();
        let mut pose = m.rest.clone();
        pose[3].q = axis(Z, 40.);
        let w = m.world(&pose);
        let hand = fingers(&m, &b, 0, &w);
        let index = hand.iter().find(|f| f.joints[0] == 1).unwrap();
        assert!((index.pts[3] - w[3].pt(X * 0.02)).len() < 1e-9);
    }

    #[test]
    fn a_gap_between_two_parts_is_not_solid() {
        let (m, body) = hands();
        let mut pose = m.rest.clone();
        let (c, h) = bar(0.02);
        let top = V(c.0, 0.06, c.2);
        let parts = [(c, h, AXES), (top, h, AXES)];
        let centre = c.lerp(top, 0.5);
        let half = h + (top - c) * 0.5;
        grasp(&m, &body, &mut pose, 0, centre, half, AXES, 1., false);
        assert!(same(&pose, &m.rest));
        grasp_parts(
            &m,
            &body,
            &mut pose,
            0,
            centre,
            half,
            AXES,
            1.,
            false,
            &parts,
            (centre, -V::Y),
            |_| 0.,
        );
        assert!(!same(&pose, &m.rest));
        assert!(index_gap(&m, &pose, (c, h)) > 0.);
        assert!(index_gap(&m, &pose, (top, h)) > 0.);
    }

    #[test]
    fn sphere_contacts_follow_the_radius_not_the_box_corner() {
        let prop = Prop {
            sphere: true,
            centre: V::default(),
            half: V(1., 1., 1.),
            axes: AXES,
        };
        assert!((prop.probe(V(0.6, 0.8, 0.)).0).abs() < 1e-10);
        assert!(prop.probe(V(0.9, 0.9, 0.)).0 > 0.);
    }

    #[test]
    fn a_thin_bar_is_wrapped_further_than_a_thick_one() {
        let (m, body) = hands();
        let curl = |s: f64| {
            let mut pose = m.rest.clone();
            let (c, h) = bar(s);
            grasp(&m, &body, &mut pose, 0, c, h, AXES, 1., false);
            pose[1..4].iter().map(|t| deg(t.q)).sum::<f64>()
        };
        let (thin, thick) = (curl(0.015), curl(0.03));
        assert!(thin > thick + 5., "{thin} vs {thick}");
    }

    #[test]
    fn a_finger_starting_inside_opens_to_the_surface() {
        let (m, body) = hands();
        let mut pose = m.rest.clone();
        pose[1].q = axis(-Z, 30.);
        let (c, h) = bar(0.03);
        assert!(index_gap(&m, &pose, (c, h)) == 0.);
        grasp(&m, &body, &mut pose, 0, c, h, AXES, 1., false);
        let gap = index_gap(&m, &pose, (c, h));
        assert!((0.005..0.0095).contains(&gap), "gap {gap}");
    }

    #[test]
    fn the_grip_turns_with_the_hand_and_prop() {
        let (m, body) = hands();
        let (c, h) = bar(0.015);
        let mut still = m.rest.clone();
        grasp(&m, &body, &mut still, 0, c, h, AXES, 1., false);
        let r = Q::from_euler_zyx_deg(V(35., -50., 110.));
        let mut turned = m.rest.clone();
        turned[0].q = r;
        grasp(
            &m,
            &body,
            &mut turned,
            0,
            r.rot(c),
            h,
            AXES.map(|a| r.rot(a)),
            1.,
            false,
        );
        assert!(same(&turned[1..7], &still[1..7]));
    }

    #[test]
    fn weight_scales_the_turn() {
        let (m, body) = hands();
        let (c, h) = bar(0.015);
        let turn = |weight: f64| {
            let mut pose = m.rest.clone();
            grasp(&m, &body, &mut pose, 0, c, h, AXES, weight, false);
            deg(pose[1].q)
        };
        assert!(turn(1.) > 1. && (turn(0.5) * 2. - turn(1.)).abs() < 1e-6);
    }

    #[test]
    fn unreachable_props_and_unsupported_rigs_keep_the_pose() {
        let (m, body) = hands();
        let (c, h) = bar(0.015);
        let no_arm = Body {
            arms: [None, None],
            ..body.clone()
        };
        let no_fingers = Body {
            fingers: Default::default(),
            ..body.clone()
        };
        for (body, side, centre, weight) in [
            (&body, 0, V(0.09, -1., 0.), 1.),
            (&body, 0, c, 0.),
            (&body, 0, c, f64::NAN),
            (&body, 2, c, 1.),
            (&no_arm, 0, c, 1.),
            (&no_fingers, 0, c, 1.),
        ] {
            let mut pose = m.rest.clone();
            grasp(&m, body, &mut pose, side, centre, h, AXES, weight, false);
            assert!(same(&pose, &m.rest), "side {side} weight {weight}");
        }
    }
    #[test]
    fn a_ball_is_gripped_at_its_round_surface() {
        let (m, body) = hands();
        let (c, r) = (V(0.09, -0.045, 0.01), 0.03);
        let mut pose = m.rest.clone();
        grasp(&m, &body, &mut pose, 0, c, V(r, r, r), AXES, 1., true);
        // a zero-size box measures the distance to the centre
        let gap = index_gap(&m, &pose, (c, V::default())) - r;
        assert!((0.007..0.0095).contains(&gap), "gap {gap}");
    }

    #[test]
    fn a_card_closer_than_the_skin_does_not_push_the_finger_open() {
        let (m, body) = hands();
        // bank-card size, its face 5 mm under the knuckles; the skin alone would ask for 8.5 mm
        let card = (V(0.09, -0.0054, 0.01), V(0.0427, 0.0004, 0.027));
        let mut pose = m.rest.clone();
        grasp(&m, &body, &mut pose, 0, card.0, card.1, AXES, 1., false);
        let turn = deg(pose[1].q);
        assert!(turn < 1., "knuckle turned {turn} degrees");
        let gap = index_gap(&m, &pose, card);
        assert!((0.004..0.0051).contains(&gap), "gap {gap}");
    }
}
