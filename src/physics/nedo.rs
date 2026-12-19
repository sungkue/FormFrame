use super::{DT, M, Model, R, V, World, fail, opt, relative_air};
use crate::json::*;
use std::{
    ops::Range,
    sync::{Arc, OnceLock},
};

/// One mesh solver per garment material. Only immutable frame displacements escape into
/// the shot. The solver and its topology/velocity buffers stay with the live actor.
pub(super) struct Cloth {
    solver: crate::nedo::Cloth,
    pub(super) ranges: Vec<Option<Range<usize>>>,
    indices: Vec<Vec<usize>>,
    masks: Vec<[f64; 3]>,
    gravity: f64,
    wind: [f64; 2],
    drag: [f64; 2],
    targets: Vec<V>,
    body: Vec<V>,
    skin: Vec<V>,
    accelerations: Vec<V>,
    snapshot: OnceLock<Arc<[V]>>,
}

fn ramp(a: f64, b: f64, v: f64) -> f64 {
    crate::timeline::smoothstep(((v - a) / (b - a).max(1e-10)).clamp(0., 1.))
}

// Each disconnected panel needs its own attachment. Prefer the least mobile seam
// in the rig weights. Unrigged panels use the top edge, with a fallback for flat cloth.
fn seams(points: &[V], faces: &[[u32; 3]], masks: &mut [[f64; 3]]) -> Vec<bool> {
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut parent: Vec<_> = (0..points.len()).collect();
    for &[a, b, c] in faces {
        let a = root(&mut parent, a as usize);
        for v in [b, c] {
            let other = root(&mut parent, v as usize);
            parent[other] = a;
        }
    }
    let mut bounds = vec![([f64::INFINITY; 4], [f64::NEG_INFINITY; 4]); points.len()];
    let values = |i: usize, mask: [f64; 3]| {
        let V(x, y, z) = points[i];
        [mask.into_iter().fold(0., f64::max), -y, -z, -x]
    };
    for (i, &mask) in masks.iter().enumerate() {
        let r = root(&mut parent, i);
        let (lo, hi) = &mut bounds[r];
        for (k, v) in values(i, mask).into_iter().enumerate() {
            lo[k] = lo[k].min(v);
            hi[k] = hi[k].max(v);
        }
    }
    masks
        .iter_mut()
        .enumerate()
        .map(|(i, mask)| {
            let (lo, hi) = bounds[root(&mut parent, i)];
            let Some(k) = (0..4).find(|&k| hi[k] - lo[k] > 1e-8) else {
                return true;
            };
            let fraction = (values(i, *mask)[k] - lo[k]) / (hi[k] - lo[k]);
            if hi[0] <= 1e-8 {
                mask[0] = fraction;
            }
            fraction <= 0.05
        })
        .collect()
}

impl Cloth {
    pub(super) fn new(c: &J, m: &Model, rest: &World, scale: V) -> R<Self> {
        for key in [
            "SkirtHz",
            "SkirtZeta",
            "SkirtInertia",
            "SkirtMax",
            "SleeveHz",
            "SleeveZeta",
            "SleeveInertia",
            "SleeveMax",
            "SleeveSag",
            "TwistHz",
            "TwistZeta",
            "TwistInertia",
            "TwistMax",
            "YawRateMax",
        ] {
            if c[key] != J::Null {
                return fail(&format!("cloth_sway.{key} is not supported by NeDO"));
            }
        }
        let name = c["material"].s()?;
        let chosen = m.doc["materials"]
            .list()?
            .iter()
            .position(|v| v["name"].s().ok() == Some(name))
            .ok_or_else(|| format!("cloth_sway material '{name}' missing"))?;
        let id = |key: &str, default: &str| -> R<Option<usize>> {
            if c[key] == J::Null {
                Ok(m.id(default).ok())
            } else {
                Ok(Some(m.id(c[key].s()?)?))
            }
        };
        let hip = id("hips", "hips")?;
        let arms = [
            (id("forearm_l", "forearm.L")?, id("hand_l", "hand.L")?, ".L"),
            (id("forearm_r", "forearm.R")?, id("hand_r", "hand.R")?, ".R"),
        ];
        let belt = opt(c, "BeltAboveHips", 0.025, 0.)?;
        let gravity = opt(c, "gravity", 9.81, 0.)?;
        let wind = [
            opt(c, "SkirtWindDrag", 0.09, 0.)?,
            opt(c, "SleeveWindDrag", 0.04, 0.)?,
        ];
        let drag = if relative_air(c, "SkirtDrag")? {
            wind
        } else {
            [opt(c, "SkirtDrag", 0.04, 0.)?, 0.]
        };
        let mut points = Vec::new();
        let mut faces = Vec::new();
        let mut body_faces = Vec::new();
        let mut body_count = 0;
        let mut ranges = Vec::new();
        let mut indices = Vec::new();
        let mut masks = Vec::new();
        for mesh in &m.meshes {
            let selected = mesh.material == Some(chosen);
            let (base, tris) = if selected {
                (points.len(), &mut faces)
            } else {
                (body_count, &mut body_faces)
            };
            // Accessors can be shared between primitives. NeDO requires every
            // solver vertex to have an incident face. Compact just this primitive
            // and retain the inverse map for applying frame offsets to its skin.
            let skin = mesh.skin(rest);
            let mut map = vec![u32::MAX; skin.len()];
            let mut used = Vec::new();
            for &[a, b, c] in &mesh.triangles {
                if a >= skin.len() || b >= skin.len() || c >= skin.len() {
                    return fail("cloth_sway triangle index out of range");
                }
                if (skin[b] - skin[a]).cross(skin[c] - skin[a]).len() <= 1e-14 {
                    continue;
                }
                for i in [a, b, c] {
                    if map[i] == u32::MAX {
                        map[i] = u32::try_from(base + used.len())?;
                        used.push(i);
                    }
                }
                tris.push([map[a], map[b], map[c]]);
            }
            indices.push(used);
            let used = &indices[indices.len() - 1];
            if !selected || used.is_empty() {
                body_count += used.len();
                ranges.push(None);
                continue;
            }
            ranges.push(Some(base..base + used.len()));
            for &i in used {
                let p = skin[i];
                points.push(p);
                let mut groups = [0.; 3];
                for &(j, weight) in mesh.weights.get(i).into_iter().flatten() {
                    let bone = mesh.binds[j].0;
                    let name = m.names[bone].as_str();
                    if hip.is_some()
                        && (hip == Some(bone)
                            || m.parent[bone] == hip && !matches!(name, "spine" | "chest"))
                    {
                        groups[0] += weight;
                    }
                    for (k, (fore, hand, suffix)) in arms.into_iter().enumerate() {
                        if fore == Some(bone)
                            || hand == Some(bone)
                            || name.ends_with(suffix)
                                && ["upper_arm", "elbow_support", "sleeve_support"]
                                    .iter()
                                    .any(|s| name.starts_with(s))
                        {
                            groups[k + 1] += weight;
                        }
                    }
                }
                groups = groups.map(|v| ramp(0.4, 0.7, v));
                for (k, (fore, hand, _)) in arms.into_iter().enumerate() {
                    if let (Some(e), Some(h)) = (fore, hand) {
                        let axis = rest[h].1 - rest[e].1;
                        let d = p - rest[e].1;
                        let along = d.dot(axis.unit());
                        groups[k + 1] *= ramp(0.035, 0.08, (d - axis.unit() * along).len())
                            * ramp(-0.02, axis.len(), along);
                    }
                }
                masks.push(groups);
            }
        }
        if faces.is_empty() {
            return fail("cloth_sway material has no triangle primitive");
        }
        if let Some(hip) = hip {
            let height = rest[hip].1.1 + belt;
            let hem = points
                .iter()
                .zip(&masks)
                .filter(|(_, w)| w[0] > 0.)
                .fold(height, |y, (p, _)| y.min(p.1));
            for (p, w) in points.iter().zip(&mut masks) {
                w[0] *= ((height - p.1) / (height - hem).max(1e-8))
                    .clamp(0., 1.)
                    .powf(1.5);
            }
        }
        let pins = seams(&points, &faces, &mut masks);
        // Skin targets are in world metres. Include the actor placement scale in
        // rest lengths so scaling an actor does not artificially stretch the fabric.
        for p in &mut points {
            *p = V(p.0 * scale.0, p.1 * scale.1, p.2 * scale.2);
        }
        if faces.iter().any(|face| {
            let [a, b, c] = face.map(|i| points[i as usize]);
            (b - a).cross(c - a).len() <= 1e-14
        }) {
            return fail("cloth_sway actor scale collapses a cloth triangle");
        }
        let solver = crate::nedo::Cloth::new(points, faces, pins, body_faces, None)?;
        Ok(Self {
            solver,
            ranges,
            indices,
            masks,
            gravity,
            wind,
            drag,
            targets: vec![],
            body: Vec::with_capacity(body_count),
            accelerations: vec![],
            skin: vec![],
            snapshot: OnceLock::new(),
        })
    }

    pub(super) fn vertices(&self) -> usize {
        self.masks.len()
    }

    pub(super) fn advance(&mut self, m: &Model, w: &World, p: M, wind: V) -> R<()> {
        self.snapshot.take();
        self.body.clear();
        self.accelerations.clear();
        let initial = self.targets.is_empty();
        self.targets.resize(self.vertices(), V::default());
        for ((mesh, range), used) in m.meshes.iter().zip(&self.ranges).zip(&self.indices) {
            if used.is_empty() {
                continue;
            }
            mesh.skin_into(w, &mut self.skin);
            if let Some(range) = range {
                for (i, &vertex) in range.clone().zip(used) {
                    let target = p.pt(self.skin[vertex]);
                    self.accelerations.push(target - self.targets[i]);
                    self.targets[i] = target;
                }
            } else {
                self.body.extend(used.iter().map(|&i| p.pt(self.skin[i])));
            }
        }
        let restart = initial || self.solver.reset_on_cut(&self.accelerations, &self.body);
        for (delta, &[skirt, l, r]) in self.accelerations.iter_mut().zip(&self.masks) {
            let k = usize::from(l.max(r) > skirt);
            let velocity = if restart {
                V::default()
            } else {
                *delta * (1. / DT)
            };
            *delta = wind * self.wind[k] - velocity * self.drag[k];
        }
        self.solver.step(
            &self.targets,
            &self.body,
            &self.accelerations,
            DT,
            self.gravity,
        )
    }

    // Offsets apply to the exact output-time skin even between 120 Hz samples.
    // Allocate only for displayed frames, once across repeated views of a tick.
    pub(super) fn snapshot(&self) -> Arc<[V]> {
        self.snapshot
            .get_or_init(|| {
                self.solver
                    .positions()
                    .iter()
                    .zip(&self.targets)
                    .map(|(&a, &b)| a - b)
                    .collect()
            })
            .clone()
    }

    pub(super) fn apply(&self, mid: usize, offsets: &[V], verts: &mut [V]) -> bool {
        let Some(range) = self.ranges.get(mid).and_then(Option::as_ref) else {
            return false;
        };
        let Some(deltas) = offsets.get(range.clone()) else {
            return false;
        };
        for (&i, &delta) in self.indices[mid].iter().zip(deltas) {
            verts[i] = verts[i] + delta;
        }
        true
    }

    pub(super) fn bone_offsets(&self, offsets: &[V]) -> [V; 3] {
        let mut sums = [V::default(); 3];
        let mut weights = [0.; 3];
        for (&v, w) in offsets.iter().zip(&self.masks) {
            for k in 0..3 {
                sums[k] = sums[k] + v * w[k];
                weights[k] += w[k];
            }
        }
        std::array::from_fn(|k| sums[k] * (1. / weights[k].max(1e-8)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separate_panels_use_rig_weight_or_top_edge() {
        let points = [
            V(0., 1., 0.),
            V(0.1, 1., 0.),
            V(0., 0., 0.),
            V(0., 0.1, 1.),
            V(0., 0., 1.),
            V(0.1, 0., 1.),
        ];
        let mut masks = [[0.; 3]; 6];
        masks[0][1] = 1.;
        masks[1][1] = 1.;
        assert_eq!(
            seams(&points, &[[0, 1, 2], [3, 4, 5]], &mut masks),
            [false, false, true, true, false, false]
        );
        assert!(masks[4][0] > 0.);
    }
}

#[test]
#[allow(clippy::manual_is_multiple_of)]
fn cloth_seams_ignore_panel_index_order() {
    // Two separate three-row panels per variant, no rig weights: top edge must be the seam,
    // and mask[0] must become the normalized top-edge fraction (0, 0.5, 1) per panel.
    // Vertex index permutations and face order stress connected-component root lookup.
    for v in 0..8usize {
        let n = 2 + v;
        let total = 6 * n;
        let perm = |l: usize| match v % 4 {
            0 => l,
            1 => total - 1 - l,
            2 => (l + total / 3) % total,
            _ => {
                if l % 2 == 0 {
                    l / 2
                } else {
                    total - 1 - l / 2
                }
            }
        };
        let mut points = vec![V(0., 0., 0.); total];
        let mut want = vec![(false, 0.0f64); total];
        let mut faces = Vec::new();
        for p in 0..2usize {
            let h = if p == 0 { 1.0 } else { 1.0 + v as f64 };
            for r in 0..3usize {
                for j in 0..n {
                    let l = perm(p * 3 * n + r * n + j);
                    let y = 3.0 * p as f64 + h * (1.0 - 0.5 * r as f64);
                    let x = j as f64 * 0.1 + 10.0 * p as f64;
                    points[l] = V(x as _, y as _, p as _);
                    want[l] = (r == 0, 0.5 * r as f64);
                }
            }
            let id = |rr: usize, jj: usize| perm(p * 3 * n + rr * n + jj);
            for r in 0..2usize {
                for j in 0..n - 1 {
                    let (a, b, c, d) = (id(r, j), id(r + 1, j), id(r, j + 1), id(r + 1, j + 1));
                    faces.push([a as _, b as _, c as _]);
                    faces.push([c as _, b as _, d as _]);
                }
            }
        }
        if v % 2 == 1 {
            faces.reverse();
        }
        let mut masks = vec![[0.; 3]; total];
        let got = seams(&points, &faces, &mut masks);
        assert_eq!(got.len(), total, "variant {v}: seam count mismatch");
        for i in 0..total {
            assert_eq!(
                got[i], want[i].0,
                "variant {v} vertex {i}: seam flag (want top edge only)"
            );
            let m = masks[i][0] as f64;
            assert!(
                (m - want[i].1).abs() < 1e-4,
                "variant {v} vertex {i}: mask[0]={m}, want top-edge fraction {}",
                want[i].1
            );
        }
    }
}
