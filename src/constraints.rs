use crate::{
    R, fail,
    json::*,
    kinematics::{axis, range, vec3, weight},
    kinematics::{ik, turn},
    math::*,
    model::*,
    quality::{Bodies, Capsules, apparel},
    surface::Surface,
};
use std::collections::{BTreeMap, BTreeSet};

pub struct Target {
    bones: [usize; 3],
    anchor: Option<usize>,
    point: V,
    pole: Option<V>,
    pole_parent: Option<usize>,
    frames: (usize, usize),
    weight: f64,
}
impl Target {
    pub fn read(m: &Model, j: &J, n: usize) -> R<Self> {
        let ids = j["bones"]
            .items()?
            .iter()
            .map(|v| m.id(v.s()?))
            .collect::<R<Vec<_>>>()?;
        let bones: [usize; 3] = ids.try_into().map_err(|_| "IK needs three bones")?;
        if m.parent[bones[2]] != Some(bones[1]) || m.parent[bones[1]] != Some(bones[0]) {
            return fail("IK bones must form a parent-child chain");
        }
        let anchor = j["target_bone"].s().ok().map(|s| m.id(s)).transpose()?;
        if anchor.is_some() == (j["target_pos"] != J::Null) {
            return fail("IK needs exactly one target_bone or target_pos");
        }
        let parent = m.parent[bones[0]].filter(|_| j["pole_space"].s().ok() == Some("local"));
        crate::kinematics::pole_local(j)?;
        Ok(Self {
            pole_parent: parent,
            bones,
            anchor,
            point: vec3(if anchor.is_some() {
                &j["target_offset"]
            } else {
                &j["target_pos"]
            })?,
            pole: if j["pole"] == J::Null {
                None
            } else {
                let pole = vec3(&j["pole"])?;
                Some(parent.map_or(pole, |i| m.world(&m.rest)[i].decomp().q.inv().rot(pole)))
            },
            frames: range(j, n)?,
            weight: weight(&j["weight"])?,
        })
    }
    /// Solves the goal on `frame` and returns its reach deficit (0 off its frames).
    pub fn apply(&self, m: &Model, p: &mut [Tr], frame: usize) -> f64 {
        if self.weight == 0. || !(self.frames.0..=self.frames.1).contains(&frame) {
            return 0.;
        }
        let w = m.world(p);
        let goal = self.anchor.map_or(self.point, |i| w[i].pt(self.point));
        let [a, b, c] = self.bones;
        let deficit = crate::kinematics::reach_deficit(w[a].1, w[b].1, w[c].1, goal);
        let reach = (w[b].1 - w[a].1).len() + (w[c].1 - w[b].1).len();
        let d = goal - w[a].1;
        let soft = reach * 0.001;
        let start = reach - soft;
        let goal = if d.len() > start && soft > 0. {
            w[a].1 + d.unit() * (start + soft * (1. - (-(d.len() - start) / soft).exp()))
        } else {
            goal
        };
        let prev = self.bones.map(|i| p[i].q);
        ik(
            m,
            p,
            self.bones,
            goal,
            self.pole
                .map(|p| self.pole_parent.map_or(p, |i| w[i].decomp().q.rot(p)))
                .unwrap_or(V(0., 0., 1.)),
            self.pole.is_some(),
        );
        for (id, q) in self.bones.into_iter().zip(prev) {
            p[id].q = q.slerp(p[id].q, self.weight)
        }
        deficit
    }
    pub fn bones(&self) -> [usize; 3] {
        self.bones
    }
    pub fn frames(&self) -> (usize, usize) {
        self.frames
    }
}
pub fn limit(m: &Model, p: &mut [Tr], i: usize, lo: f64, hi: f64) {
    let mut d = m.rest[i].q.inv() * p[i].q;
    if d.1 < 0. {
        d = Q(-d.0, -d.1)
    }
    let angle = 2. * d.0.len().atan2(d.1).to_degrees();
    let clamped = angle.clamp(lo, hi);
    if angle != clamped {
        p[i].q = (m.rest[i].q
            * axis(
                if d.0.len() > 1e-10 {
                    d.0.unit()
                } else {
                    V(1., 0., 0.)
                },
                clamped,
            ))
        .unit()
    }
}
pub struct Apparel {
    capsules: Capsules,
    bodies: Bodies,
    chains: BTreeSet<usize>,
}
impl Apparel {
    pub fn read(m: &Model, cfg: &J, chains: &[(usize, f64)]) -> R<Self> {
        let (capsules, bodies) = apparel(m, cfg)?;
        let mut ids: BTreeSet<_> = chains.iter().map(|v| v.0).collect();
        for c in cfg["chains"].list()? {
            for k in c["bones"].items()? {
                ids.insert(m.id(k.s()?)?);
            }
        }
        Ok(Self {
            capsules,
            bodies,
            chains: ids,
        })
    }
    fn corrections(&self, m: &Model, w: &crate::model::World) -> (f64, BTreeMap<usize, (f64, Q)>) {
        let mut turns = BTreeMap::new();
        let mut total = 0.;
        let mut scan = |ids: &[usize], out: &dyn Fn(V) -> V| {
            for &id in ids {
                let mesh = &m.meshes[id];
                if self.chains.is_empty() && mesh.binds.is_empty() {
                    continue;
                }
                let stride = mesh.verts.len().div_ceil(128).max(1);
                for (sample, v) in mesh.skin_samples(w, stride).into_iter().enumerate() {
                    let k = sample * stride;
                    let delta = out(v);
                    let depth = delta.len();
                    total += depth * depth;
                    if depth < 1e-9 {
                        continue;
                    }
                    let mut bone = mesh
                        .weights
                        .get(k)
                        .and_then(|weights| weights.iter().max_by(|a, b| a.1.total_cmp(&b.1)))
                        .map_or(mesh.node, |&(j, _)| mesh.binds[j].0);
                    if !self.chains.is_empty() {
                        while !self.chains.contains(&bone) {
                            if let Some(i) = m.parent[bone] {
                                bone = i
                            } else {
                                break;
                            }
                        }
                        if !self.chains.contains(&bone) {
                            continue;
                        }
                    }
                    let arm = v - w[bone].1;
                    if arm.len() < 1e-8 {
                        continue;
                    }
                    let q = Q::arc(arm, arm + delta);
                    let angle = 2. * q.1.abs().min(1.).acos().to_degrees();
                    if angle < 1e-8 {
                        continue;
                    }
                    let item = turns.entry(bone).or_insert((0., Q::default()));
                    if depth > item.0 {
                        *item = (depth, Q::default().slerp(q, (4. / angle).min(1.)))
                    }
                }
            }
        };
        for (ids, a, b, r) in &self.capsules {
            let d = w[*b].1 - w[*a].1;
            scan(ids, &|p| {
                let u = ((p - w[*a].1).dot(d) / d.dot(d).max(1e-12)).clamp(0., 1.);
                let radial = p - w[*a].1 - d * u;
                let normal = if radial.len() > 1e-9 {
                    radial.unit()
                } else {
                    d.perp()
                };
                normal * (*r - radial.len()).max(0.)
            })
        }
        for (ids, body) in &self.bodies {
            let mut tris = vec![];
            for &k in body {
                let mesh = &m.meshes[k];
                let verts = mesh.skin(w);
                tris.extend(mesh.triangles.iter().map(|tri| tri.map(|i| verts[i])))
            }
            let surface = Surface::build(tris);
            scan(ids, &|p| surface.outward(p));
        }
        (total, turns)
    }
    pub fn apply(&self, m: &Model, p: &mut [Tr]) {
        if self.capsules.is_empty() && self.bodies.is_empty() {
            return;
        }
        let mut w = m.world(p);
        let (mut cost, mut turns) = self.corrections(m, &w);
        for _ in 0..3 {
            if turns.is_empty() {
                break;
            }
            let prev = p.to_vec();
            for (i, (_, q)) in turns {
                turn(m, p, &w, i, q)
            }
            w = m.world(p);
            let next = self.corrections(m, &w);
            if next.0 >= cost {
                p.copy_from_slice(&prev);
                break;
            }
            (cost, turns) = next;
        }
    }
}
