//! Rest-space collision envelopes. Bind palette indices are local to each primitive.
//! Build once per actor; animated endpoints follow the posed skeleton.
use crate::{body::Body, math::V, model::Model};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    Head,
    Torso,
    Upper(usize),
    Fore(usize),
    Hand(usize),
    Finger(usize),
    Thigh(usize),
    Shin(usize),
    Foot(usize),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Part {
    pub a: usize,
    pub b: usize,
    pub r: f64,
    pub kind: Kind,
}

#[derive(Clone, Default, Debug)]
pub(super) struct Profile {
    pub flex: [V; 2],
    pub chest_surface: [Option<(V, V)>; 2],
    pub palm: [Palm; 2],
    pub torso: f64,
    pub depth: f64,
    pub hand: [f64; 2],
    pub forearm: [f64; 2],
    pub parts: Vec<Part>,
}

#[derive(Default, Clone, Copy, Debug)]
pub(super) struct Palm {
    pub along: V,
    pub inward: V,
    pub thickness: f64,
    pub length: f64,
    pub cross: f64,
}
// Discard the outermost tail (stray weights, accessories). Keep a bone-based
// fallback for sparse joints and rigs exported without skin.
fn envelope(samples: &mut [f64], fallback: f64) -> f64 {
    if samples.len() < 6 {
        return fallback;
    }
    let i = (samples.len() - 1) * 95 / 100;
    let r = *samples.select_nth_unstable_by(i, f64::total_cmp).1;
    if r.is_finite() && r > 0. {
        r.min(3. * fallback)
    } else {
        fallback
    }
}

impl Profile {
    pub(super) fn new(m: &Model, b: &Body) -> Self {
        use Kind::*;
        let w = m.world(&m.rest);
        let at = |i: usize| w[i].1;
        let span = |i: usize, j: usize| (at(i) - at(j)).len();
        let trunk = b.pelvis.zip(b.chest.or(b.spine.last().copied()));
        let length = trunk.map_or(0., |(a, z)| span(a, z));
        let hips = b.legs.each_ref().map(|leg| leg.as_ref()?.upper);
        let radius = match hips {
            [Some(l), Some(r)] => (span(l, r) * 0.5).max(length * 0.18),
            _ => length * 0.25,
        };
        let mut parts = Vec::new();
        let mut owner = vec![None; w.len()];
        let mut add = |a: usize, z: usize, r: f64, kind: Kind| {
            if r > 0. {
                owner[a] = Some(parts.len());
                parts.push(Part { a, b: z, r, kind });
            }
        };
        if let Some((a, z)) = trunk {
            add(a, z, radius, Torso);
        }
        if let Some(h) = b.head {
            add(
                h,
                h,
                (length * 0.28).max(b.neck.last().map_or(0., |&n| span(n, h))),
                Head,
            );
        }
        for side in 0..2 {
            if let Some(leg) = &b.legs[side]
                && let Some([u, l, f]) = leg.chain()
            {
                add(u, l, span(u, l) * 0.21, Thigh(side));
                add(l, f, span(l, f) * 0.15, Shin(side));
                add(f, leg.toe.unwrap_or(f), span(l, f) * 0.14, Foot(side));
            }
            let Some(arm) = &b.arms[side] else { continue };
            let hand = arm.end;
            let mut size = radius * 0.35;
            if let Some([u, l, h]) = arm.chain() {
                if let Some(g) = arm.girdle
                    && Some(g) != b.chest
                    && g != u
                {
                    add(g, u, span(u, l) * 0.18, Torso);
                }
                add(u, l, span(u, l) * 0.19, Upper(side));
                add(l, h, span(l, h) * 0.15, Fore(side));
                size = span(l, h) * 0.14;
            }
            let prefix = if side == 0 { "left_" } else { "right_" };
            let digits: Vec<_> = b
                .fingers
                .iter()
                .filter(|(name, i)| {
                    name.starts_with(prefix)
                        && !b.helpers.contains(*i)
                        && std::iter::successors(m.parent[**i], |&p| m.parent[p]).any(|p| p == hand)
                })
                .map(|(name, &i)| (name, i))
                .collect();
            let knuckle = digits
                .iter()
                .filter(|(name, _)| name.contains("middle") && !name.contains("metacarpal"))
                .min_by(|a, b| span(a.1, hand).total_cmp(&span(b.1, hand)))
                .map_or(hand, |x| x.1);
            add(hand, knuckle, size, Hand(side));
            for &(_, i) in &digits {
                let next = digits
                    .iter()
                    .find(|x| m.parent[x.1] == Some(i))
                    .map_or(i, |x| x.1);
                add(i, next, size * 0.26, Finger(side));
            }
        }
        if parts.is_empty() {
            return Self::default();
        }
        let body = trunk.and_then(|(a, _)| owner[a]);
        if let Some((_, chest)) = trunk {
            owner[chest] = body;
        }
        for &i in &m.order {
            if owner[i].is_none() {
                owner[i] = m.parent[i].and_then(|p| owner[p]);
            }
        }
        let mut palm = [Palm::default(); 2];
        for part in &parts {
            if let Hand(side) = part.kind
                && part.a != part.b
            {
                let wrist = w[part.a];
                let local = |i| wrist.decomp().q.inv().rot(at(i) - wrist.1);
                let along = local(part.b);
                let thumb = parts.iter().find(|p| {
                    p.kind == Finger(side)
                        && m.parent[p.a] == Some(part.a)
                        && m.names[p.a].to_lowercase().contains("thumb")
                });
                let Some(thumb) = thumb else { continue };
                let mut across = V::default();
                for d in &parts {
                    if d.kind == Finger(side) && m.parent[d.a] == Some(part.a) && d.a != thumb.a {
                        let v = local(d.a) - along;
                        if along.cross(v).len() > along.cross(across).len() {
                            across = v;
                        }
                    }
                }
                let n = along.cross(across).unit();
                if n.len() < 0.5 || n.dot(local(thumb.a)).abs() < along.len() * 1e-6 {
                    continue;
                }
                let inward = n * n.dot(local(thumb.a)).signum();
                palm[side] = Palm {
                    along: along.unit(),
                    inward,
                    length: along.len(),
                    thickness: 0.,
                    cross: 0.,
                };
            }
        }
        let mut skin: [Vec<V>; 2] = Default::default();
        let mut chest_surface = [None; 2];
        let mut frontmost = [0.; 2];
        let mut distances = vec![Vec::new(); parts.len()];
        let mut depths = Vec::new();
        let hand_frame = b.arms.each_ref().map(|arm| {
            arm.as_ref()
                .map(|arm| (w[arm.end].decomp().q.inv(), at(arm.end)))
        });
        let mut verts = Vec::new();
        for mesh in &m.meshes {
            if mesh.binds.is_empty() && owner[mesh.node].is_none() {
                continue;
            }
            mesh.skin_into(&w, &mut verts);
            for (i, &p) in verts.iter().enumerate() {
                let joint = mesh
                    .weights
                    .get(i)
                    .and_then(|ws| {
                        ws.iter()
                            .filter(|x| x.1 > 0.)
                            .max_by(|a, b| a.1.total_cmp(&b.1))
                    })
                    .and_then(|&(j, _)| mesh.binds.get(j))
                    .map_or(mesh.node, |x| x.0);
                let Some(k) = owner[joint] else { continue };
                let part = parts[k];
                if let Hand(side) | Finger(side) = part.kind
                    && !mesh.binds.is_empty()
                    && let Some((rotation, origin)) = hand_frame[side]
                {
                    let d = rotation.rot(p - origin);
                    if d.len() < palm[side].length * 2.5 {
                        skin[side].push(d);
                    }
                }
                if Some(joint) == b.chest && Some(k) == body {
                    let v = p - at(joint);
                    if v.len() < length {
                        for (i, sign) in [-1., 1.].into_iter().enumerate() {
                            let n = (b.frame.front + b.frame.right * (sign * 0.35)).unit();
                            let dot = v.dot(n);
                            if dot > frontmost[i] {
                                frontmost[i] = dot;
                                chest_surface[i] = Some((w[joint].inv_dir(v), w[joint].inv_dir(n)));
                            }
                        }
                    }
                }
                let axis = at(part.b) - at(part.a);
                let d = p - at(part.a);
                let radial =
                    d - axis * (d.dot(axis) / axis.dot(axis).max(f64::MIN_POSITIVE)).clamp(0., 1.);
                if Some(k) == body {
                    depths.push(radial.dot(b.frame.front).abs());
                    distances[k].push(radial.dot(b.frame.right).abs());
                } else {
                    distances[k].push(radial.len());
                }
            }
        }
        // Fit a common supporting plane, including the thumb. Pick the roll
        // with the least stand-off and retain its actual surface witness.
        for (hand, points) in palm.iter_mut().zip(&skin) {
            if points.is_empty() {
                continue;
            }
            let mut best = f64::INFINITY;
            let normal = hand.inward;
            for i in -12..=12 {
                let dir = (normal + hand.along.cross(normal) * (i as f64 / 16.)).unit();
                let mut h = 0.;
                let mut point = V::default();
                for &p in points {
                    let d = p.dot(dir);
                    if d > h {
                        h = d;
                        point = p;
                    }
                }
                if h < best {
                    best = h;
                    hand.thickness = h;
                    hand.length = point.dot(hand.along);
                    hand.cross = point.dot(hand.along.cross(dir));
                    hand.inward = dir;
                }
            }
        }
        let mut profile = Self {
            flex: b.arms.each_ref().map(|l| {
                l.as_ref()
                    .and_then(|l| l.chain())
                    .map_or(V::default(), |ids| super::elbow::bind(b, &w, ids))
            }),
            chest_surface,
            palm,
            parts,
            torso: radius,
            depth: radius,
            hand: [0.; 2],
            forearm: [0.; 2],
        };
        for (k, part) in profile.parts.iter_mut().enumerate() {
            let r = envelope(&mut distances[k], part.r);
            if Some(k) == body {
                profile.depth = envelope(&mut depths, part.r);
                profile.torso = r;
                part.r = profile.depth;
            } else {
                part.r = r;
            }
            if let Hand(s) = part.kind {
                profile.hand[s] = part.r;
            } else if let Fore(s) = part.kind {
                profile.forearm[s] = part.r;
            }
        }
        profile
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{json::J, math::Tr, model::Mesh};

    #[test]
    fn same_rig_different_skin_and_stray_joint_weights() {
        let mut points: Vec<_> = (0..64)
            .map(|i| {
                let t = i as f64 * std::f64::consts::TAU / 64.;
                V(0.2 * t.cos(), 0.25, 0.1 * t.sin())
            })
            .collect();
        points.push(V(25., 0., 17.));
        let mut m = Model {
            deps: vec![],
            doc: J::Null,
            bin: vec![],
            names: vec!["hips".into(), "chest".into(), "head".into()],
            parent: vec![None, Some(0), Some(1)],
            order: vec![0, 1, 2],
            rest: vec![
                Tr::default(),
                Tr {
                    t: V::Y * 0.5,
                    ..Default::default()
                },
                Tr {
                    t: V::Y * 0.2,
                    ..Default::default()
                },
            ],
            meshes: vec![Mesh {
                node: 2,
                targets: vec![],
                defaults: vec![],
                material: None,
                double_sided: false,
                uv: vec![],
                weights: vec![vec![(0, 0.1), (1, 0.9)]; points.len()],
                binds: vec![
                    (
                        2,
                        Tr {
                            t: -V::Y * 0.7,
                            ..Default::default()
                        }
                        .mat(),
                    ),
                    (0, Tr::default().mat()),
                ],
                verts: points,
                normals: vec![],
                colors: vec![],
                shell_mask: vec![],
                triangles: vec![],
            }],
        };
        let b = Body {
            pelvis: Some(0),
            chest: Some(1),
            head: Some(2),
            ..Default::default()
        };
        let narrow = Profile::new(&m, &b);
        assert!((0.19..=0.2).contains(&narrow.torso));
        assert!((0.095..=0.1).contains(&narrow.depth));
        for p in &mut m.meshes[0].verts {
            p.0 *= 1.4;
        }
        let broad = Profile::new(&m, &b);
        assert!((broad.torso / narrow.torso - 1.4).abs() < 1e-9);
        assert_eq!(broad.depth, narrow.depth);
        m.meshes.clear();
        assert_eq!(Profile::new(&m, &b).depth, 0.125);
    }
}
