//! Locomotion body plan, built from `crate::body::Body`: the support limbs and what locomotion adds
//! to them (contact point, girdle, hip height, foot type, knee pole, mass).
use super::{BodyKind, Foot, Girdle, LocoBody, LocoLimb, Request};
use crate::{
    R,
    body::{Body, Plan},
    dynamics::mass::{MassOptions, MassPreset, estimate},
    fail,
    json::J,
    math::V,
    model::Model,
};
use std::collections::BTreeSet;

/// A `tuning` value (`parse` fills every key with its default).
pub(super) fn tune<'a>(req: &'a Request, key: &str) -> R<&'a J> {
    Ok(req
        .tuning
        .get(key)
        .ok_or_else(|| format!("locomotion.tuning.{key}: no value"))?)
}

struct Chain {
    role: String,
    bones: [usize; 3],
    girdle: Girdle,
    left: bool,
    node: usize,
    at: V,
}

pub(crate) fn resolve(m: &Model, req: &Request, base: &Body) -> R<LocoBody> {
    let rest = m.world(&m.rest);
    let pos: Vec<V> = rest.iter().map(|w| w.1).collect();
    let mut kids = vec![vec![]; pos.len()];
    for (i, p) in m.parent.iter().enumerate() {
        if let Some(p) = *p {
            kids[p].push(i)
        }
    }
    let skin: BTreeSet<usize> = m
        .meshes
        .iter()
        .flat_map(|mesh| mesh.binds.iter().map(|b| b.0))
        .collect();
    let keep = |n: usize| (skin.is_empty() || skin.contains(&n)) && !base.helpers.contains(&n);
    let band = tune(req, "contact_band")?.f()?;
    let quad = base.plan == Plan::Quadruped;
    let mut chains = vec![];
    for (girdle, left) in [
        (Girdle::Hind, true),
        (Girdle::Hind, false),
        (Girdle::Front, true),
        (Girdle::Front, false),
    ] {
        let kind = match (girdle, quad) {
            (Girdle::Hind, true) => "hind_leg",
            (Girdle::Hind, false) => "leg",
            (Girdle::Front, true) => "front_leg",
            (Girdle::Front, false) => "arm",
        };
        let role = format!("{kind}.{}", if left { "L" } else { "R" });
        let needed = match base.plan {
            Plan::Biped => girdle == Girdle::Hind,
            Plan::Quadruped => true,
            Plan::Other => false,
        };
        match base.chain(m, &role, "locomotion") {
            Ok(bones) => {
                let (node, at) = contact_of(&kids, &pos, &keep, bones[2], pos[bones[0]].1, band);
                chains.push(Chain {
                    role,
                    bones,
                    girdle,
                    left,
                    node,
                    at,
                });
            }
            Err(e) if needed => return Err(e),
            Err(_) => {}
        }
    }
    let heights: Vec<(f64, f64, Girdle)> = chains
        .iter()
        .map(|c| (c.at.1, pos[c.bones[0]].1, c.girdle))
        .collect();
    let support = supports(base.plan, &heights, tune(req, "support_frac")?.f()?);
    let sup: Vec<&Chain> = chains
        .iter()
        .zip(&support)
        .filter(|(_, s)| **s)
        .map(|(c, _)| c)
        .collect();
    if sup.len() < 2 {
        let ground = heights.iter().map(|h| h.0).fold(f64::INFINITY, f64::min);
        let found: Vec<String> = chains
            .iter()
            .map(|c| format!("{} {:.3}", c.role, c.at.1 - ground))
            .collect();
        return fail(&format!(
            "locomotion: {} support limbs (rig plan {}; chains with contact height above ground: {}); accepted: 2 or more support limbs; set rig_roles plan and its leg chains",
            sup.len(),
            base.plan.as_str(),
            if found.is_empty() {
                "none".to_string()
            } else {
                found.join(", ")
            }
        ));
    }
    let kind = kind_of(&sup.iter().map(|c| c.girdle).collect::<Vec<_>>());
    let (forward, fwd_src) = (base.frame.front, base.frame.src.as_str());
    let right = forward.cross(V::Y);
    let ground_y = sup.iter().map(|c| c.at.1).fold(f64::INFINITY, f64::min);
    let mean =
        |cs: &[&Chain]| cs.iter().fold(V::default(), |s, c| s + c.at) * (1. / cs.len() as f64);
    let mid = mean(&sup);
    let center = V(mid.0, ground_y, mid.2);
    let plantigrade_frac = tune(req, "plantigrade_frac")?.f()?;
    let limbs: Vec<LocoLimb> = sup
        .iter()
        .enumerate()
        .map(|(j, c)| {
            let [u, k, e] = c.bones;
            let (pu, pk, pe) = (pos[u], pos[k], pos[e]);
            let len = (pk - pu).len() + (pe - pk).len();
            let hip_h = pu.1 - ground_y;
            let foot = if pe.1 - ground_y <= plantigrade_frac * hip_h
                && (c.at - pe).dot(forward) > 0.1 * len
            {
                Foot::Plantigrade
            } else {
                Foot::Digitigrade
            };
            let d = (pe - pu).unit();
            let bend = (pk - pu) - d * (pk - pu).dot(d);
            let side = if c.left { "L" } else { "R" };
            LocoLimb {
                key: match kind {
                    BodyKind::Biped => side.to_string(),
                    BodyKind::Quadruped => {
                        format!("{}{side}", if c.girdle == Girdle::Hind { "H" } else { "F" })
                    }
                    BodyKind::Custom => format!("limb{j}"),
                },
                bones: c.bones,
                contact_node: c.node,
                contact: c.at,
                heel: match foot {
                    Foot::Plantigrade => V(pe.0, c.at.1, pe.2),
                    Foot::Digitigrade => c.at,
                },
                girdle: c.girdle,
                left: c.left,
                hip_h,
                len,
                leg_l: (c.at - pu).len(),
                // A straight rest limb has no bend: knees point forward, elbows back.
                pole_body: if bend.len() >= 0.1 * len {
                    bend.unit()
                } else if c.girdle == Girdle::Hind {
                    forward
                } else {
                    -forward
                },
                foot,
                neutral: [(c.at - center).dot(right), (c.at - center).dot(forward)],
            }
        })
        .collect();
    let hip_h = limbs.iter().map(|l| l.hip_h).sum::<f64>() / limbs.len() as f64;
    // A biped's front girdle comes from its arms, which do not carry it.
    let uppers = |g: Girdle| -> Vec<usize> {
        chains
            .iter()
            .zip(&support)
            .filter(|(c, s)| c.girdle == g && (**s || kind == BodyKind::Biped))
            .map(|(c, _)| c.bones[0])
            .collect()
    };
    let girdle_bones = [
        lca(&m.parent, &uppers(Girdle::Hind)),
        lca(&m.parent, &uppers(Girdle::Front)).or(base.chest),
    ];
    let girdle_dist = match girdle_bones {
        [Some(h), Some(f)] => (pos[f] - pos[h]).dot(forward).abs(),
        _ => 0.,
    };
    let arms = chains
        .iter()
        .zip(&support)
        .filter(|(c, s)| !**s && c.girdle == Girdle::Front)
        .map(|(c, _)| c.bones)
        .collect();
    let root = base.root.or(girdle_bones[0]).unwrap_or(limbs[0].bones[0]);
    let depth = |b: &usize| std::iter::successors(Some(*b), |&i| m.parent[i]).count();
    let mut spine = base.spine.clone();
    spine.extend(base.chest.filter(|c| !base.spine.contains(c)));
    spine.sort_by_key(depth);
    let mut neck = base.neck.clone();
    neck.sort_by_key(depth);
    let preset = match &req.body["mass_preset"] {
        J::Null if kind == BodyKind::Quadruped => MassPreset::QuadrupedBeast,
        v => MassPreset::parse(v).map_err(|e| format!("locomotion.body.mass_preset: {e}"))?,
    };
    let mass = estimate(
        m,
        &rest,
        &MassOptions {
            preset,
            ..Default::default()
        },
    );
    let com_rest = mass.com(&rest, &[root]);
    let group = |g: Girdle| {
        let cs: Vec<&Chain> = sup.iter().copied().filter(|c| c.girdle == g).collect();
        (!cs.is_empty()).then(|| mean(&cs))
    };
    // Lever rule over the hind and front contact centroids.
    let hind_share = match (group(Girdle::Hind), group(Girdle::Front)) {
        (Some(h), Some(f)) => {
            let span = (f - h).dot(forward);
            if span.abs() < 1e-9 {
                0.5
            } else {
                (1. - (com_rest - h).dot(forward) / span).clamp(0., 1.)
            }
        }
        (Some(_), None) => 1.,
        (None, _) => 0.,
    };
    Ok(LocoBody {
        kind,
        limbs,
        forward,
        lateral: right,
        fwd_src,
        root,
        girdle_bones,
        girdle_dist,
        spine,
        neck,
        head: base.head,
        tails: if base.tail.len() >= 2 {
            vec![base.tail.clone()]
        } else {
            vec![]
        },
        arms,
        ground_y,
        hip_h,
        com_rest,
        center,
        hind_share,
        mass,
    })
}

/// The lowest joint of `end`'s subtree (`end` included, other nodes only when `keep`) and the mean
/// of the joints within `band` of the height from it up to the limb's upper joint at `upper_y`.
fn contact_of(
    kids: &[Vec<usize>],
    pos: &[V],
    keep: &dyn Fn(usize) -> bool,
    end: usize,
    upper_y: f64,
    band: f64,
) -> (usize, V) {
    let mut stack = vec![end];
    let mut joints = vec![];
    while let Some(n) = stack.pop() {
        if n == end || keep(n) {
            joints.push(n)
        }
        stack.extend(&kids[n]);
    }
    let low = joints
        .iter()
        .copied()
        .fold(end, |b, n| if pos[n].1 < pos[b].1 { n } else { b });
    let cut = pos[low].1 + band * (upper_y - pos[low].1);
    let near: Vec<V> = joints
        .iter()
        .filter(|&&n| pos[n].1 <= cut)
        .map(|&n| pos[n])
        .collect();
    let sum = near.iter().fold(V::default(), |s, &p| s + p);
    (low, sum * (1. / near.len() as f64))
}

/// Lowest common ancestor of `nodes`; for a single node, its parent.
fn lca(parent: &[Option<usize>], nodes: &[usize]) -> Option<usize> {
    let up = |n: usize| std::iter::successors(Some(n), |&i| parent[i]);
    match nodes {
        [] => None,
        [one] => parent[*one],
        [first, rest @ ..] => up(*first).find(|&c| rest.iter().all(|&n| up(n).any(|a| a == c))),
    }
}

/// Which chains `(contact y, upper joint y, girdle)` carry the body: the legs of a biped, all four
/// limbs of a quadruped, otherwise each chain whose contact lies within `frac` of its upper joint's
/// height above the lowest contact.
fn supports(plan: Plan, chains: &[(f64, f64, Girdle)], frac: f64) -> Vec<bool> {
    let ground = chains.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
    chains
        .iter()
        .map(|&(y, upper_y, g)| match plan {
            Plan::Biped => g == Girdle::Hind,
            Plan::Quadruped => true,
            Plan::Other => y - ground <= frac * (upper_y - ground),
        })
        .collect()
}

/// Body kind from the girdles of the support limbs (in leg.L, leg.R, arm.L, arm.R order).
fn kind_of(support: &[Girdle]) -> BodyKind {
    match support {
        [Girdle::Hind, Girdle::Hind] => BodyKind::Biped,
        [_, _, _, _] => BodyKind::Quadruped,
        _ => BodyKind::Custom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rig {
        parent: Vec<Option<usize>>,
        pos: Vec<V>,
    }
    impl Rig {
        fn kids(&self) -> Vec<Vec<usize>> {
            let mut kids = vec![vec![]; self.pos.len()];
            for (i, p) in self.parent.iter().enumerate() {
                if let Some(p) = *p {
                    kids[p].push(i)
                }
            }
            kids
        }
        fn contact(&self, end: usize, upper: usize) -> (usize, V) {
            contact_of(
                &self.kids(),
                &self.pos,
                &|_| true,
                end,
                self.pos[upper].1,
                0.02,
            )
        }
        fn heights(&self, chains: &[([usize; 3], Girdle)]) -> Vec<(f64, f64, Girdle)> {
            chains
                .iter()
                .map(|&(b, g)| (self.contact(b[2], b[0]).1.1, self.pos[b[0]].1, g))
                .collect()
        }
    }
    fn rig(nodes: &[(Option<usize>, [f64; 3])]) -> Rig {
        Rig {
            parent: nodes.iter().map(|n| n.0).collect(),
            pos: nodes.iter().map(|n| n.1.into()).collect(),
        }
    }
    fn close(a: V, b: V) -> bool {
        (a - b).len() < 1e-12
    }

    // hips 0; legs L 1-5 and R 6-10 (thigh, shin, foot, toe, toe end); spine 11, chest 12;
    // arms L 13-15 and R 16-18 (upper, fore, hand) held out at shoulder height.
    fn biped() -> Rig {
        let mut n = vec![(None, [0., 1., 0.])];
        for x in [0.1, -0.1] {
            let b = n.len();
            n.push((Some(0), [x, 0.95, 0.]));
            n.push((Some(b), [x, 0.5, 0.02]));
            n.push((Some(b + 1), [x, 0.08, 0.]));
            n.push((Some(b + 2), [x, 0.01, 0.12]));
            n.push((Some(b + 3), [x, 0., 0.18]));
        }
        n.push((Some(0), [0., 1.3, 0.]));
        n.push((Some(11), [0., 1.5, 0.]));
        for x in [0.2, -0.2] {
            let b = n.len();
            n.push((Some(12), [x, 1.45, 0.]));
            n.push((Some(b), [x * 2.25, 1.45, 0.]));
            n.push((Some(b + 1), [x * 3.5, 1.45, 0.]));
        }
        rig(&n)
    }

    // pelvis 0, spine 1, ribcage 2 (+Z forward); hind legs from the pelvis 3-6 / 7-10 (thigh,
    // calf, foot, toe), front legs from the ribcage 11-14 / 15-18 (clavicle, arm, hand, finger).
    fn quadruped() -> Rig {
        let mut n = vec![
            (None, [0., 1., -0.5]),
            (Some(0), [0., 1., 0.]),
            (Some(1), [0., 1., 0.5]),
        ];
        for (girdle, z, x) in [
            (0, -0.5, 0.15),
            (0, -0.5, -0.15),
            (2, 0.5, 0.15),
            (2, 0.5, -0.15),
        ] {
            let b = n.len();
            n.push((Some(girdle), [x, 0.9, z]));
            n.push((Some(b), [x, 0.5, z - 0.1]));
            n.push((Some(b + 1), [x, 0.2, z - 0.2]));
            n.push((Some(b + 2), [x, 0., z - 0.1]));
        }
        rig(&n)
    }

    #[test]
    fn the_contact_is_the_lowest_foot_joint_and_its_neighbours_within_the_band() {
        let r = biped();
        // toe end (y 0) is lowest; the toe (y 0.01) lies within 0.02 * 0.95 of it, the foot does not
        let (node, at) = r.contact(3, 1);
        assert_eq!(node, 5);
        assert!(close(at, V(0.1, 0.005, 0.15)));
        // a hand without children is its own contact
        let (node, at) = r.contact(15, 13);
        assert_eq!(node, 15);
        assert!(close(at, r.pos[15]));
    }

    #[test]
    fn a_rig_without_a_plan_picks_its_grounded_chains_as_support() {
        let r = biped();
        let h = r.heights(&[
            ([1, 2, 3], Girdle::Hind),
            ([6, 7, 8], Girdle::Hind),
            ([13, 14, 15], Girdle::Front),
            ([16, 17, 18], Girdle::Front),
        ]);
        let s = supports(Plan::Other, &h, 0.25);
        assert_eq!(s, [true, true, false, false]);
        assert!(kind_of(&[Girdle::Hind, Girdle::Hind]) == BodyKind::Biped);

        let q = quadruped();
        let h = q.heights(&[
            ([3, 4, 5], Girdle::Hind),
            ([7, 8, 9], Girdle::Hind),
            ([11, 12, 13], Girdle::Front),
            ([15, 16, 17], Girdle::Front),
        ]);
        assert_eq!(supports(Plan::Other, &h, 0.25), [true; 4]);
        assert!(
            kind_of(&[Girdle::Hind, Girdle::Hind, Girdle::Front, Girdle::Front])
                == BodyKind::Quadruped
        );
        assert!(kind_of(&[Girdle::Hind, Girdle::Hind, Girdle::Front]) == BodyKind::Custom);
        // the rig's own plan wins over heights
        assert_eq!(supports(Plan::Biped, &h, 0.25), [true, true, false, false]);
    }

    #[test]
    fn girdles_are_the_common_ancestors_of_each_pair_of_upper_joints() {
        let r = biped();
        assert_eq!(lca(&r.parent, &[1, 6]), Some(0));
        assert_eq!(lca(&r.parent, &[13, 16]), Some(12));
        assert_eq!(lca(&r.parent, &[13]), Some(12));
        assert_eq!(lca(&r.parent, &[]), None);
        let q = quadruped();
        assert_eq!(lca(&q.parent, &[3, 7]), Some(0));
        assert_eq!(lca(&q.parent, &[11, 15]), Some(2));
    }
}
