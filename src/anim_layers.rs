use crate::{
    R,
    json::J,
    math::{Q, Tr, V},
    model::{Clip, Model},
};

fn rotation_vector(mut q: Q) -> V {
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
    pub(crate) fn remove_root_motion(&mut self, root: usize) {
        // chain_root already realigns root XZ and heading; height still blends inertially.
        if let Some(offset) = self.offsets.get_mut(root) {
            offset.t = V(0., offset.t.1, 0.);
            offset.tv = V(0., offset.tv.1, 0.);
            offset.r.1 = 0.;
            offset.rv.1 = 0.;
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
