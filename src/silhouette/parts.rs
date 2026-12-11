use super::{
    mask::{Panel, Target},
    raster::{Surface, draw},
};
use crate::{R, fail, json::*, math::*, model::*};

pub(super) const NAMES: [&str; 14] = [
    "",
    "lower_torso",
    "upper_torso",
    "head",
    "arm_left",
    "arm_right",
    "leg_left",
    "leg_right",
    "front_left",
    "front_right",
    "back_left",
    "back_right",
    "tail",
    "other",
];
const OTHER: u8 = 13;
fn classify(name: &str, quad: bool) -> Option<u8> {
    let n = name
        .rsplit([':', '|'])
        .next()
        .unwrap_or(name)
        .to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["tail"]) {
        return Some(12);
    }
    if has(&["head", "face", "neck", "jaw", "skull", "eye"]) {
        return Some(3);
    }
    if quad && let Some(left) = side(&n) {
        if has(&["front", "fore"]) {
            return Some(8 + u8::from(!left));
        }
        if has(&["hind", "back", "rear"]) {
            return Some(10 + u8::from(!left));
        }
    }
    if has(&[
        "chest",
        "spine1",
        "spine2",
        "spine01",
        "spine02",
        "clavicle",
        "shoulder",
        "upper_torso",
        "back_middle",
    ]) {
        return Some(2);
    }
    if let Some(left) = side(&n) {
        if has(&["arm", "elbow", "wrist", "hand", "finger"]) {
            return Some(if quad { 8 } else { 4 } + u8::from(!left));
        }
        if has(&["leg", "thigh", "calf", "shin", "foot", "knee", "toe"]) {
            return Some(if quad { 10 } else { 6 } + u8::from(!left));
        }
    }
    if has(&["pelvis", "hips", "root", "waist", "lower_torso", "spine0"]) {
        return Some(1);
    }
    if has(&["spine", "torso", "withers"]) {
        return Some(2);
    }
    None
}
pub struct Anatomy {
    pub(super) bones: Vec<u8>,
    pub(super) weights: [f64; 14],
}
impl Anatomy {
    pub fn new<'a>(m: &Model, j: &J, roles: impl Iterator<Item = (usize, &'a str)>) -> R<Self> {
        let id = |s: &str| {
            NAMES
                .iter()
                .position(|&k| k == s && !s.is_empty())
                .ok_or_else(|| {
                    format!(
                        "unknown silhouette part {s}{}",
                        crate::discovery::name_help(
                            s,
                            NAMES.iter().copied().filter(|n| !n.is_empty())
                        )
                    )
                })
        };
        let mut bones = vec![0; m.names.len()];
        if let J::Obj(o) = &j["part_bones"] {
            for (part, refs) in o {
                let p = id(part)? as u8;
                for b in refs.items()? {
                    let i = m.id(b.s()?)?;
                    if bones[i] != 0 {
                        return fail("duplicate part bone");
                    }
                    bones[i] = p;
                }
            }
        }
        let named = |words: &[&str]| {
            m.names
                .iter()
                .any(|n| side(n).is_some() && words.iter().any(|w| n.to_lowercase().contains(w)))
        };
        let mut mapped = vec![None; m.names.len()];
        for (i, role) in roles {
            if !role.contains('+') {
                mapped[i] = Some(role)
            }
        }
        let quad = mapped
            .iter()
            .flatten()
            .any(|r| r.contains("front_left_paw") || r.contains("back_left_thai"))
            || (named(&["front", "foreleg"]) && named(&["back", "rear", "hind"]))
            || bones.iter().any(|p| (8..12).contains(p));
        for &i in &m.order {
            if bones[i] == 0 {
                bones[i] = classify(&m.names[i], quad)
                    .or_else(|| mapped[i].and_then(|r| classify(r, quad)))
                    .or_else(|| m.parent[i].map(|p| bones[p]))
                    .unwrap_or(OTHER)
            }
        }
        let mut weights = [1.3; 14];
        weights[1] = 1.;
        weights[2] = 1.;
        weights[OTHER as usize] = 1.;
        if let J::Obj(o) = &j["part_weights"] {
            for (part, v) in o {
                let w = v.f()?;
                if w < 0. {
                    return fail("negative part weight");
                }
                weights[id(part)?] = w;
            }
        }
        Ok(Self { bones, weights })
    }
    pub fn labels(&self, meshes: &[Mesh]) -> Vec<Vec<u8>> {
        meshes
            .iter()
            .map(|m| {
                (0..m.verts.len())
                    .map(|i| {
                        let joint = m
                            .weights
                            .get(i)
                            .and_then(|v| v.iter().max_by(|a, b| a.1.total_cmp(&b.1)))
                            .map_or(m.node, |v| m.binds[v.0].0);
                        self.bones[joint]
                    })
                    .collect()
            })
            .collect()
    }
}

// Interpolate inverse camera depth and perspective-correct vertex membership at pixel centers.
pub(super) fn raster_parts(
    meshes: &[Mesh],
    verts: &[Vec<V>],
    labels: &[Vec<u8>],
    panel: &Panel,
    s: usize,
) -> Vec<u8> {
    let mut out = Surface::new(s);
    let mut offset = 0;
    for ((mesh, points), ids) in meshes.iter().zip(verts).zip(labels) {
        draw(
            &mut out,
            points,
            ids,
            mesh.triangles
                .iter()
                .copied()
                .enumerate()
                .map(|(i, t)| (offset + i, t)),
            panel,
            s,
        );
        offset += mesh.triangles.len();
    }
    out.ids
}
// The source has no anatomical labels. Exclude pixels explained by other visible parts.
pub(super) fn metrics(
    ids: &[u8],
    t: &Target,
    s: usize,
    scale: (f64, f64),
    affected: u16,
) -> Vec<(usize, [f64; 6])> {
    let mut boxes = [[s, s, 0, 0]; 14];
    for (i, &p) in ids.iter().enumerate() {
        if p == 0 || affected & (1 << p) == 0 {
            continue;
        }
        let b = &mut boxes[p as usize];
        let (x, y) = (i % s, i / s);
        b[0] = b[0].min(x);
        b[1] = b[1].min(y);
        b[2] = b[2].max(x + 1);
        b[3] = b[3].max(y + 1);
    }
    let mut out = vec![];
    for (p, [l, top, r, b]) in boxes.into_iter().enumerate() {
        if r == 0 {
            continue;
        }
        let pad = 2.max((r - l).max(b - top) / 5);
        let (mut a, mut n, mut common, mut dist) = (0usize, 0usize, 0usize, 0usize);
        let (mut ax, mut ay, mut bx, mut by) = (0., 0., 0., 0.);
        for y in top.saturating_sub(pad)..(b + pad).min(s) {
            for x in l.saturating_sub(pad)..(r + pad).min(s) {
                let i = y * s + x;
                let part = ids[i] as usize;
                if part != 0 && part != p {
                    continue;
                }
                if part == p {
                    a += 1;
                    ax += x as f64;
                    ay += y as f64;
                    dist += t.dist[i] as usize;
                    common += t.mask[i] as usize;
                }
                if t.mask[i] != 0 {
                    n += 1;
                    bx += x as f64;
                    by += y as f64;
                }
            }
        }
        let (dx, dy) = if n == 0 {
            (0., 0.)
        } else {
            (
                (ax / a as f64 - bx / n as f64) / scale.0,
                (ay / a as f64 - by / n as f64) / scale.1,
            )
        };
        out.push((
            p,
            [
                100. * common as f64 / (a + n - common) as f64,
                100. * common as f64 / a as f64,
                dist as f64 / a as f64 / (scale.0 * scale.1).sqrt(),
                dx,
                dy,
                dx.hypot(dy),
            ],
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visible_label_is_independent_of_draw_order() {
        let mut mesh = Mesh {
            node: 0,
            verts: vec![],
            weights: vec![],
            binds: vec![],
            triangles: vec![[0, 1, 2], [3, 4, 5]],
            normals: vec![],
            colors: vec![],
            shell_mask: vec![],
            uv: vec![],
            material: None,
            targets: vec![],
            defaults: vec![],
            double_sided: false,
        };
        let points = [vec![
            V(1., 1., 2.),
            V(6., 1., 2.),
            V(1., 6., 2.),
            V(1., 1., 4.),
            V(6., 1., 4.),
            V(1., 6., 4.),
        ]];
        let ids = [vec![3, 3, 3, 12, 12, 12]];
        let panel = Panel {
            name: String::new(),
            p: [[1., 0., 0., 0.], [0., -1., 0., 7.], [0., 0., 0., 1.]],
            scale: (1., 1.),
            frames: vec![],
            viewport: [0, 0, 8, 8],
        };
        for _ in 0..2 {
            let labels = raster_parts(std::slice::from_ref(&mesh), &points, &ids, &panel, 8);
            assert_eq!(labels[4 * 8 + 2], 12);
            assert!(!labels.contains(&3));
            mesh.triangles.reverse();
        }
    }
    #[test]
    fn humanoid_and_quadruped_part_classification() {
        for (quad, examples) in [
            (
                false,
                [
                    "hips",
                    "upperchest",
                    "skull",
                    "upper_arm.L",
                    "RightHand",
                    "LeftUpLeg",
                    "shin.R",
                    "tail",
                ],
            ),
            (
                true,
                [
                    "pelvis",
                    "back_middle",
                    "jaw",
                    "front_left_leg",
                    "front_right_paw",
                    "hind_left_thigh",
                    "back_right_paw",
                    "tail0",
                ],
            ),
        ] {
            let expected = if quad {
                [1, 2, 3, 8, 9, 10, 11, 12]
            } else {
                [1, 2, 3, 4, 5, 6, 7, 12]
            };
            assert_eq!(examples.map(|n| classify(n, quad).unwrap()), expected);
        }
    }
}
