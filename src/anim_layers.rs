use crate::{
    R,
    json::J,
    math::{M, Q, Tr, V},
    model::{Clip, Model},
};

pub(crate) fn rotation_vector(mut q: Q) -> V {
    q = q.unit();
    if q.1 < 0. {
        q = Q(-q.0, -q.1);
    }
    let len = q.0.len();
    if len < 1e-12 {
        V::default()
    } else {
        q.0 * (2. * len.atan2(q.1) / len)
    }
}

fn rotation(v: V) -> Q {
    let angle = v.len();
    if angle < 1e-12 {
        Q::default()
    } else {
        Q(v * ((angle * 0.5).sin() / angle), (angle * 0.5).cos())
    }
}

fn additive(base: Tr, reference: Tr, clip: Tr, weight: f64) -> Tr {
    Tr {
        t: base.t + (clip.t - reference.t) * weight,
        q: (base.q * Q::default().slerp(reference.q.inv() * clip.q, weight)).unit(),
        ..base
    }
}

fn decay(x: f64, velocity: f64, duration: f64, time: f64) -> f64 {
    if time >= duration {
        return 0.;
    }
    let u = (time / duration).max(0.);
    // Quintic Hermite: keeps x0 and v0 at u=0 (zero initial accel), reaches x=v=a=0 at u=1.
    let u3 = u.powi(3);
    let position = 1. + u3 * (-10. + u * (15. - 6. * u));
    let speed = u + u3 * (-6. + u * (8. - 3. * u));
    x * position + velocity * duration * speed
}

/// Keeps only the world-Y (vertical) part of `v`, a translation or velocity expressed in the local
/// space of `parent` (world matrix of the parent node; `None` for a scene root).
fn world_vertical(parent: Option<M>, v: V) -> V {
    let Some(pm) = parent else {
        return V(0., v.1, 0.);
    };
    let [x, y, z] = pm.0;
    let det = x.dot(y.cross(z));
    if det.abs() > 1e-12 {
        let w = pm.dir(v);
        pm.inv_dir(V(0., w.1, 0.))
    } else {
        // Near-singular parent matrix: project onto the parent's up axis instead of inverting.
        let up_in_parent = pm.decomp().q.inv().rot(V::Y).unit();
        up_in_parent * v.dot(up_in_parent)
    }
}

struct Offset {
    t: V,
    tv: V,
    r: V,
    rv: V,
}
pub(crate) struct Inertial {
    offsets: Vec<Offset>,
    duration: f64,
}
impl Inertial {
    pub(crate) fn remove_root_motion(&mut self, m: &Model, next: &[Tr], root: usize) {
        // chain_root already realigns root XZ and heading; height still blends inertially.
        // It measures both on the world transform of `root`, which includes every ancestor node,
        // so the world XZ / world-Y yaw part is stripped from `root` and from all of its ancestors.
        let world = m.world(next);
        let mut cur = Some(root);
        while let Some(node) = cur {
            if let Some(offset) = self.offsets.get_mut(node) {
                // Translation offsets live in the parent's local space.
                let parent = m.parent.get(node).copied().flatten().map(|p| world[p]);
                offset.t = world_vertical(parent, offset.t);
                offset.tv = world_vertical(parent, offset.tv);
                // `apply` right-multiplies the offset, so world orientation is `node_wq * q_off`:
                // world +Y has to be expressed in the node's own local frame.
                let node_wq = world[node].decomp().q;
                let up_local = node_wq.inv().rot(V::Y).unit();
                // q_off = q_twist * q_swing with the twist about world Y; only the swing is kept.
                let q_off = rotation(offset.r);
                let proj = up_local * q_off.0.dot(up_local);
                let len2 = proj.dot(proj) + q_off.1 * q_off.1;
                let q_twist = if len2 < 1e-12 {
                    Q::default()
                } else {
                    Q(proj, q_off.1).unit()
                };
                let q_swing = (q_twist.inv() * q_off).unit();
                offset.r = rotation_vector(q_swing);
                offset.rv = offset.rv - up_local * offset.rv.dot(up_local);
            }
            cur = m.parent.get(node).copied().flatten();
        }
    }
    pub(crate) fn new(
        prev: &[Tr],
        last: &[Tr],
        next: &[Tr],
        next_after: &[Tr],
        dt: f64,
        duration: f64,
    ) -> Self {
        let offsets = prev
            .iter()
            .zip(last)
            .zip(next.iter().zip(next_after))
            .map(|((&a, &b), (&c, &d))| {
                let r = rotation_vector(c.q.inv() * b.q);
                let source_velocity =
                    rotation_vector(c.q.inv() * b.q * a.q.inv() * c.q) * (1. / dt);
                let target_velocity = rotation_vector(c.q.inv() * d.q) * (1. / dt);
                Offset {
                    t: b.t - c.t,
                    tv: ((b.t - a.t) - (d.t - c.t)) * (1. / dt),
                    r,
                    rv: source_velocity - target_velocity,
                }
            })
            .collect();
        Self { offsets, duration }
    }
    pub(crate) fn apply(&self, pose: &mut [Tr], t: f64) {
        for (p, o) in pose.iter_mut().zip(&self.offsets) {
            let d = |x: V, v: V| {
                V(
                    decay(x.0, v.0, self.duration, t),
                    decay(x.1, v.1, self.duration, t),
                    decay(x.2, v.2, self.duration, t),
                )
            };
            p.t = p.t + d(o.t, o.tv);
            p.q = (p.q * rotation(d(o.r, o.rv))).unit();
        }
    }
}

pub(crate) struct Additive {
    clip: Clip,
    reference: Vec<Tr>,
    mask: Vec<bool>,
    weight: f64,
    repeat: bool,
    from: usize,
    to: usize,
}
impl Additive {
    pub(crate) fn parse(m: &Model, j: &J) -> R<Vec<Self>> {
        j.list()?
            .iter()
            .map(|entry| {
                let clip = m.clip(entry["clip"].s()?)?;
                let reference = if entry["ref"].s().unwrap_or("first_frame") == "@rest" {
                    m.rest.clone()
                } else {
                    clip.pose(m, 0.)
                };
                let mut mask = vec![entry["bones"] == J::Null; m.rest.len()];
                for bone in entry["bones"].list()? {
                    mask[m.id(bone.s()?)?] = true;
                }
                if entry["include_children"] == J::Bool(true) {
                    for &i in &m.order {
                        if m.parent[i].is_some_and(|p| mask[p]) {
                            mask[i] = true;
                        }
                    }
                }
                let from = entry["from_frame"].opt_u(0)?;
                let to = entry["to_frame"].opt_u(usize::MAX)?;
                if from > to {
                    return crate::fail("additive_layers from_frame exceeds to_frame");
                }
                Ok(Self {
                    clip,
                    reference,
                    mask,
                    weight: entry["weight"].opt_f(1.)?,
                    repeat: entry["loop"] != J::Bool(false),
                    from,
                    to,
                })
            })
            .collect()
    }
    pub(crate) fn apply(&self, m: &Model, pose: &mut [Tr], frame: f64, fps: f64) {
        if frame < self.from as f64 || frame > self.to as f64 {
            return;
        }
        let mut t = (frame - self.from as f64) / fps;
        if self.repeat && self.clip.duration > 0. {
            t %= self.clip.duration;
        }
        let overlay = self.clip.pose(m, t);
        for (i, p) in pose.iter_mut().enumerate() {
            if self.mask[i] {
                *p = additive(*p, self.reference[i], overlay[i], self.weight);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inertial_velocity_does_not_jump_at_half_turn() {
        let pose = |degrees: f64| Tr {
            q: rotation(V(0., degrees.to_radians(), 0.)),
            ..Tr::default()
        };
        for (a, b) in [(178., 179.), (179., 181.)] {
            let x = Inertial::new(&[pose(a)], &[pose(b)], &[pose(0.)], &[pose(0.)], 1., 1.);
            let mut start = [pose(0.)];
            let mut after = start;
            x.apply(&mut start, 0.);
            x.apply(&mut after, 1e-5);
            let speed = rotation_vector(start[0].q.inv() * after[0].q).len() / 1e-5;
            assert!(speed < 3f64.to_radians(), "{a} -> {b}: {speed}");
        }
    }
    /// 0 Armature: scene root with the Blender Z-up -> Y-up rest rotation (+90 deg about X) and `scale`.
    /// 1 Hips: rolled rest orientation (no local axis lines up with world Y). 2 Spine. 3 Prop: unrelated root.
    fn rolled_rig(scale: f64) -> (Model, Vec<Tr>) {
        let armature = Tr {
            t: V(0.3, 0., -0.2),
            q: rotation(V(std::f64::consts::FRAC_PI_2, 0., 0.)),
            s: V(scale, scale, scale),
        };
        let rest = vec![
            armature,
            Tr {
                t: armature.mat().inv_dir(V(0., 0.95, 0.)),
                q: rotation(V(0.3, -0.5, 0.7)),
                ..Tr::default()
            },
            Tr {
                t: V(0., 0.25, 0.),
                q: rotation(V(0.1, 0., 0.2)),
                ..Tr::default()
            },
            Tr {
                t: V(1., 0., 1.),
                ..Tr::default()
            },
        ];
        let m = Model {
            deps: vec![],
            doc: J::Null,
            bin: vec![],
            names: ["Armature", "Hips", "Spine", "Prop"]
                .map(String::from)
                .to_vec(),
            parent: vec![None, Some(0), Some(1), None],
            order: vec![0, 1, 2, 3],
            rest: rest.clone(),
            meshes: vec![],
        };
        (m, rest)
    }
    fn still(bones: usize) -> Inertial {
        let offsets = (0..bones)
            .map(|_| Offset {
                t: V::default(),
                tv: V::default(),
                r: V::default(),
                rv: V::default(),
            })
            .collect();
        Inertial {
            offsets,
            duration: 1.,
        }
    }
    #[test]
    fn chained_root_keeps_only_world_vertical_translation() {
        // 1: plain rig, 0.01: Mixamo-in-Blender armature scale, 1e-5: determinant below 1e-12 (projection fallback).
        for scale in [1., 0.01, 1e-5] {
            let (m, next) = rolled_rig(scale);
            let world = m.world(&next);
            let (armature, hips, spine, prop) = (0, 1, 2, 3);
            // World-space (offset, velocity) carried by the Armature ancestor and by the Hips below it.
            let on_armature = (V(0.7, 0.25, -0.4), V(-1.2, 0.5, 0.9));
            let on_hips = (V(-0.3, -0.1, 0.6), V(0.8, -0.35, -0.4));
            let kept = V(0.01, -0.02, 0.03);
            let mut x = still(next.len());
            // The Armature is a scene root: its translation is already in world space.
            x.offsets[armature].t = on_armature.0;
            x.offsets[armature].tv = on_armature.1;
            // Hips translation lives in the rotated (and scaled) Armature space.
            x.offsets[hips].t = world[armature].inv_dir(on_hips.0);
            x.offsets[hips].tv = world[armature].inv_dir(on_hips.1);
            for i in [spine, prop] {
                x.offsets[i].t = kept;
                x.offsets[i].tv = kept;
            }
            x.remove_root_motion(&m, &next, hips);
            let hips_at = |t: f64| {
                let mut pose = next.clone();
                x.apply(&mut pose, t);
                m.world(&pose)[hips].1
            };
            // World XZ is gone from the whole chain; world height still blends in.
            let moved = hips_at(0.) - world[hips].1;
            let height = on_armature.0.1 + on_hips.0.1;
            assert!(
                (moved - V(0., height, 0.)).len() < 1e-9,
                "scale {scale}: moved {moved:?}"
            );
            let velocity = (hips_at(1e-6) - hips_at(0.)) * 1e6;
            let climb = on_armature.1.1 + on_hips.1.1;
            assert!(
                (velocity - V(0., climb, 0.)).len() < 1e-6,
                "scale {scale}: velocity {velocity:?}"
            );
            // Nodes outside the root's ancestor chain keep their inertial offset.
            for i in [spine, prop] {
                assert_eq!((x.offsets[i].t - kept).len(), 0.);
                assert_eq!((x.offsets[i].tv - kept).len(), 0.);
            }
        }
    }
    #[test]
    fn chained_root_strips_world_yaw_and_keeps_tilt() {
        let turn = |a: Q, b: Q| rotation_vector(a.inv() * b).len();
        // World up seen from the bone: its pitch/roll against gravity, whatever the heading.
        let lean = |q: Q| q.inv().rot(V::Y);
        // Pitch + roll about horizontal world axes.
        let tilt = rotation(V(0.3, 0., -0.2));
        // World angular velocity: only its Y (yaw rate) component may be removed.
        let spin = V(0.4, 1.7, -0.6);
        let child = V(0.1, 0.2, 0.3);
        for scale in [1., 0.01] {
            let (m, next) = rolled_rig(scale);
            let world = m.world(&next);
            let (armature, hips, spine) = (0, 1, 2);
            let hips_wq = world[hips].decomp().q;
            let hips_q = |x: &Inertial| {
                let mut pose = next.clone();
                x.apply(&mut pose, 0.);
                m.world(&pose)[hips].decomp().q
            };
            // Both the rolled Hips and its rotated Armature ancestor can carry the turn.
            for carrier in [hips, armature] {
                let wq = world[carrier].decomp().q;
                // 90 and 150 deg are far outside the small-angle range of a rotation vector.
                for yaw_deg in [20f64, 90., 150.] {
                    let label = format!("scale {scale}, node {carrier}, yaw {yaw_deg}");
                    let yaw = rotation(V(0., yaw_deg.to_radians(), 0.));
                    let mut x = still(next.len());
                    // World orientation `yaw * tilt * rest`, written as a right-multiplied local offset.
                    x.offsets[carrier].r = rotation_vector(wq.inv() * yaw * tilt * wq);
                    x.offsets[carrier].rv = wq.inv().rot(spin);
                    x.offsets[spine].r = child;
                    x.offsets[spine].rv = child;
                    let before = hips_q(&x);
                    assert!(turn(before, yaw * tilt * hips_wq) < 1e-9, "{label}");
                    x.remove_root_motion(&m, &next, hips);
                    let after = hips_q(&x);
                    // The world-Y turn is gone and exactly the original lean is left.
                    assert!(
                        turn(after, tilt * hips_wq) < 1e-9,
                        "{label}: off by {} rad",
                        turn(after, tilt * hips_wq)
                    );
                    assert!((lean(after) - lean(before)).len() < 1e-9, "{label}");
                    let rate = wq.rot(x.offsets[carrier].rv);
                    assert!(
                        (rate - V(spin.0, 0., spin.2)).len() < 1e-9,
                        "{label}: world angular velocity {rate:?}"
                    );
                    // Bones below the root keep their inertial offset.
                    assert_eq!((x.offsets[spine].r - child).len(), 0.);
                    assert_eq!((x.offsets[spine].rv - child).len(), 0.);
                }
            }
            // A half-turn about a horizontal world axis has no world-Y twist to remove: kept as is.
            let half = hips_wq.inv() * rotation(V(std::f64::consts::PI, 0., 0.)) * hips_wq;
            let mut x = still(next.len());
            x.offsets[hips].r = rotation_vector(half);
            x.remove_root_motion(&m, &next, hips);
            assert!(turn(rotation(x.offsets[hips].r), half) < 1e-9);
        }
    }
    #[test]
    fn decay_endpoints() {
        let (x, v, t) = (2., -1., 1.);
        assert!((decay(x, v, t, 0.) - x).abs() < 1e-12);
        assert_eq!(decay(x, v, t, t), 0.);
        assert!(decay(x, v, t, t - 1e-5).abs() / 1e-5 < 1e-5);
        // Offset velocity is preserved at the seam (C1 continuity).
        assert!(((decay(x, v, t, 1e-6) - x) / 1e-6 - v).abs() < 1e-4);
    }
    #[test]
    fn additive_identity() {
        let base = Tr {
            t: V(1., 2., 3.),
            q: rotation(V(0.2, 0., 0.)),
            ..Tr::default()
        };
        let overlay = Tr {
            t: V(3., 4., 5.),
            q: rotation(V(0., 0.4, 0.)),
            ..Tr::default()
        };
        for result in [
            additive(base, Tr::default(), overlay, 0.),
            additive(base, overlay, overlay, 2.),
        ] {
            assert!((result.t - base.t).len() < 1e-12);
            assert!((result.q.dot(base.q).abs() - 1.).abs() < 1e-12);
        }
    }
}
