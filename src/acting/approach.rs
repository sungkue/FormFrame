//! Shorten approach paths before locomotion generates strides and foot plants.
use super::{Body, J, M, Model, Pose, Script, V, Walk, flat};
use std::sync::Arc;

#[derive(Clone, Copy)]
enum Shape {
    Actor { center: V, radius: f64, height: f64 },
    Prop(V, V),
}

fn shape(m: &Model, place: M, spec: &J) -> Option<Shape> {
    if spec["contact_role"].s().ok() == Some("ignore") {
        return None;
    }
    let body = Body::resolve(m, &spec["rig_roles"], "rig_roles").ok()?;
    let pose = Pose {
        m,
        body: &body,
        w: m.world(&m.rest),
        place,
    };
    if body.pelvis.is_some() {
        let hips = body
            .legs
            .each_ref()
            .map(|leg| leg.as_ref()?.upper.map(|b| pose.bone(b)));
        let span = match hips {
            [Some(a), Some(b)] => (a - b).len(),
            _ => 0.,
        };
        let radius = (span * 0.5).max((pose.chest() - pose.pelvis()).len() * 0.18);
        if radius > 0. {
            let center = pose.pelvis();
            return Some(Shape::Actor {
                center: V(center.0, place.1.1, center.2),
                radius,
                height: pose.head().1 - place.1.1 + radius,
            });
        }
    }
    if spec["clip"] != J::Null {
        return None;
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in m.meshes.iter().flat_map(|mesh| mesh.skin(&pose.w)) {
        for (i, x) in place.pt(p).a().into_iter().enumerate() {
            lo[i] = lo[i].min(x);
            hi[i] = hi[i].max(x);
        }
    }
    (lo[0] <= hi[0]).then(|| Shape::Prop(lo.into(), hi.into()))
}

// Distance along a horizontal unit ray. Leave room for the toes beyond the hip.
fn hit(from: V, dir: V, radius: f64, height: f64, obstacle: Shape) -> f64 {
    let pad = 2. * radius;
    let miss = f64::INFINITY;
    match obstacle {
        Shape::Actor {
            center,
            radius: other,
            height: h,
        } => {
            if center.1 >= from.1 + height || center.1 + h <= from.1 {
                return miss;
            }
            let delta = flat(center - from);
            let along = delta.dot(dir);
            let chord2 = (pad + 2. * other).powi(2) - delta.cross(dir).dot(delta.cross(dir));
            if along <= 0. || chord2 <= 0. {
                return miss;
            }
            (along - chord2.sqrt()).max(0.)
        }
        Shape::Prop(lo, hi) => {
            if hi.1 <= from.1 + radius
                || lo.1 >= from.1 + height
                || (lo.0 <= from.0 && from.0 <= hi.0 && lo.2 <= from.2 && from.2 <= hi.2)
            {
                return miss;
            }
            // Expanded slabs. If already in the margin, allow motion away.
            let mut enter = f64::NEG_INFINITY;
            let mut exit = miss;
            for (p, d, l, h) in [(from.0, dir.0, lo.0, hi.0), (from.2, dir.2, lo.2, hi.2)] {
                if d.abs() < 1e-12 {
                    if p <= l - pad || p >= h + pad {
                        return miss;
                    }
                    continue;
                }
                let a = (l - pad - p) / d;
                let b = (h + pad - p) / d;
                enter = enter.max(a.min(b));
                exit = exit.min(a.max(b));
            }
            if enter >= exit || exit <= 0. {
                return miss;
            }
            if enter < 0. {
                let nearest = V(from.0.clamp(lo.0, hi.0), from.1, from.2.clamp(lo.2, hi.2));
                if (nearest - from).dot(dir) <= 0. {
                    return miss;
                }
            }
            enter.max(0.)
        }
    }
}

pub(crate) fn clip(
    walks: &mut [Walk],
    models: &[Arc<Model>],
    places: &[M],
    specs: &[&J],
    script: &Script,
) {
    if walks.is_empty() {
        return;
    }
    let mut moving = vec![false; models.len()];
    for w in walks.iter() {
        moving[w.actor] = true;
    }
    let shapes: Vec<_> = models
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let s = specs[i];
            if script.items.iter().any(|item| item.prop == Some(i))
                || ["locomotion", "motion_6dof", "flight_6dof", "mesh_sequence"]
                    .iter()
                    .any(|&key| s[key] != J::Null)
            {
                return None;
            }
            shape(m, places[i], s)
        })
        .collect();
    walks.sort_by(|a, b| a.actor.cmp(&b.actor).then(a.t0.total_cmp(&b.t0)));
    let mut origins: Vec<_> = places.iter().map(|p| p.1).collect();
    // Reserve the first meeting of two simultaneous walks before stride
    // synthesis. The pose solver handles residual sway and unscripted motion.
    let mut paths = Vec::new();
    for w in walks.iter() {
        let from = origins[w.actor];
        let goal = V(w.goal[0], from.1, w.goal[1]);
        let d = goal - from;
        paths.push((
            from,
            d.unit() * w.speed_mps,
            w.t0 + d.len() / w.speed_mps.max(1e-9),
        ));
        origins[w.actor] = goal;
    }
    let mut limits = vec![f64::INFINITY; walks.len()];
    for (i, a) in walks.iter().enumerate() {
        let Some(Shape::Actor {
            radius: ra,
            height: ha,
            ..
        }) = shapes[a.actor]
        else {
            continue;
        };
        let (pa, va, ea) = paths[i];
        for (j, b) in walks[..i].iter().enumerate() {
            if a.actor == b.actor {
                continue;
            }
            let Some(Shape::Actor {
                radius: rb,
                height: hb,
                ..
            }) = shapes[b.actor]
            else {
                continue;
            };
            let (pb, vb, eb) = paths[j];
            let t = a.t0.max(b.t0);
            let len = ea.min(eb) - t;
            if len <= 0. || pa.1 + ha <= pb.1 || pb.1 + hb <= pa.1 {
                continue;
            }
            let delta = flat(pa + va * (t - a.t0) - pb - vb * (t - b.t0));
            let v = va - vb;
            let toward = -delta.dot(v);
            if toward <= 0. {
                continue;
            }
            let clearance = ra + rb;
            let disc = toward * toward - v.dot(v) * (delta.dot(delta) - clearance * clearance);
            if disc <= 0. {
                continue;
            }
            let hit = ((toward - disc.sqrt()) / v.dot(v)).max(0.);
            if hit <= len {
                limits[i] = limits[i].min((t + hit - a.t0) * va.len());
                limits[j] = limits[j].min((t + hit - b.t0) * vb.len());
            }
        }
    }
    for (p, place) in origins.iter_mut().zip(places) {
        *p = place.1;
    }
    for (w, pair_limit) in walks.iter_mut().zip(limits) {
        let Some(Shape::Actor { radius, height, .. }) = shapes[w.actor] else {
            continue;
        };
        let from = origins[w.actor];
        let goal = V(w.goal[0], from.1, w.goal[1]);
        let delta = goal - from;
        if delta.len() <= 1e-12 {
            continue;
        }
        let dir = delta.unit();
        let limit = shapes
            .iter()
            .enumerate()
            .filter(|(i, _)| !moving[*i])
            .filter_map(|(_, s)| *s)
            .map(|s| hit(from, dir, radius, height, s))
            .fold(pair_limit, f64::min);
        if limit < delta.len() {
            let stop = from + dir * limit;
            crate::system::adjusted(
                &format!("actors.{}.locomotion", w.actor),
                crate::json::nums(w.goal),
                crate::json::nums([stop.0, stop.2]),
                "contact_stop",
            );
            w.goal = [stop.0, stop.2];
        }
        origins[w.actor] = V(w.goal[0], from.1, w.goal[1]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn approach_and_departure() {
        let obstacle = Shape::Actor {
            center: V(0., 0., 2.),
            radius: 0.1,
            height: 1.8,
        };
        let ray = |z, dir| hit(V(0., 0., z), V(0., 0., dir), 0.1, 1.8, obstacle);
        assert!((ray(0., 1.) - 1.6).abs() < 1e-9);
        assert_eq!(ray(1.7, 1.), 0.);
        assert!(ray(1.7, -1.).is_infinite());
    }
    #[test]
    fn prop_in_path_excludes_floor_ceiling_and_set() {
        let ray = |lo, hi| hit(V::default(), V(0., 0., 1.), 0.1, 1.8, Shape::Prop(lo, hi));
        let wall = V(1., 3., 3.);
        assert!((ray(V(-1., 0., 2.), wall) - 1.8).abs() < 1e-9);
        assert!(ray(V(-1., 2., 2.), wall).is_infinite());
        assert!(ray(V(-1., 0., -1.), wall).is_infinite());
        assert!(ray(V(-1., -1., 2.), V(1., 0., 3.)).is_infinite());
        assert!(ray(V(0.5, 0., 2.), wall).is_infinite());
    }
}
