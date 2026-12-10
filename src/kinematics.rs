use crate::{R, fail, json::*, math::*, model::*};
pub(crate) fn turn(m: &Model, p: &mut [Tr], w: &crate::model::World, bone: usize, delta: Q) {
    let parent = m.parent[bone].map_or(Q::default(), |i| w[i].decomp().q);
    p[bone].q = (parent.inv() * delta * parent * p[bone].q).unit()
}
fn aim(m: &Model, p: &mut [Tr], bone: usize, child: usize, to: V) {
    let w = m.world(p);
    let parent = m.parent[bone].map_or(Tr::default().mat(), |i| w[i]);
    let a = parent.inv_dir(w[child].1 - w[bone].1);
    let b = parent.inv_dir(to);
    p[bone].q = (Q::arc(a, b) * p[bone].q).unit();
}
pub fn pole_local(j: &J) -> R<bool> {
    match &j["pole_space"] {
        J::Null => Ok(false),
        v => match v.s()? {
            "world" => Ok(false),
            "local" => Ok(true),
            _ => fail("pole_space must be world or local"),
        },
    }
}
pub fn ik(m: &Model, p: &mut [Tr], ids: [usize; 3], goal: V, pole: V, prefer_pole: bool) {
    let [a, b, c] = ids;
    let w = m.world(p);
    let (x, y, z) = (w[a].1, w[b].1, w[c].1);
    let keep = w[c].decomp().q;
    let (l, h) = ((y - x).len(), (z - y).len());
    if l.min(h) < 1e-9 {
        return;
    }
    let mut d = (goal - x).unit();
    if d.len() < 0.5 {
        d = (z - x).unit();
        if d.len() < 0.5 {
            d = V::Y
        }
    }
    let dist = (goal - x).len().clamp((l - h).abs() + 1e-10, l + h - 1e-10);
    let mut bend = (y - x) - d * (y - x).dot(d);
    if prefer_pole || bend.len() < 1e-7 {
        bend = pole - d * pole.dot(d)
    }
    if bend.len() < 1e-8 {
        bend = d.perp()
    }
    let along = (l * l + dist * dist - h * h) / (2. * dist);
    let elbow = x + d * along + bend.unit() * (l * l - along * along).max(0.).sqrt();
    aim(m, p, a, b, elbow - x);
    let w = m.world(p);
    aim(m, p, b, c, x + d * dist - w[b].1);
    let w = m.world(p);
    turn(m, p, &w, c, keep * w[c].decomp().q.inv());
}

/// Reach deficits up to this (m) are float noise: [`ik`] stops 1e-10 short of full extension.
pub(crate) const REACH_SLACK_M: f64 = 1e-9;

/// How far (m) `goal` lies outside what the two-bone chain `root`-`mid`-`end` can reach: past full
/// extension or inside its fold limit |upper - lower|. [`ik`] clamps there (no bone stretch), so the
/// chain end misses the goal by this much whatever runs after it.
pub(crate) fn reach_deficit(root: V, mid: V, end: V, goal: V) -> f64 {
    let (l, h, d) = ((mid - root).len(), (end - mid).len(), (goal - root).len());
    (d - (l + h)).max((l - h).abs() - d).max(0.)
}

/// `unreachable_deficit_m` / `unreachable_frames` on an `ik_report` row (shot and clip-edit
/// `ik_targets`) and its result warning, for the frames whose goal lay out of the chain's reach.
pub(crate) fn ik_unreachable(
    row: &mut J,
    what: &str,
    max_deficit: f64,
    frames: &[usize],
) -> Option<String> {
    if frames.is_empty() {
        return None;
    }
    let frames = crate::gate::merge_frames(frames);
    row["unreachable_deficit_m"] = J::Num(max_deficit);
    row["unreachable_frames"] = st(&frames);
    Some(format!(
        "{what}: target out of reach by up to {max_deficit:.4} m on frames {frames}; the chain was clamped at full extension or its fold limit (no bone stretch), so move the target or the actor"
    ))
}

pub(crate) fn weight(v: &J) -> R<f64> {
    let w = v.opt_f(1.)?;
    if !(0.0..=1.).contains(&w) {
        return fail("weight or strength outside 0..1");
    }
    Ok(w)
}
pub(crate) fn range(j: &J, n: usize) -> R<(usize, usize)> {
    let a = j["from_frame"].opt_u(0)?;
    let b = j["to_frame"].opt_u(n - 1)?;
    if a > b || b >= n {
        return fail("frame range outside output clip");
    }
    Ok((a, b))
}
pub(crate) fn vec3(v: &J) -> R<V> {
    Ok(if *v == J::Null {
        V::default()
    } else {
        v.numbers::<3>()?.into()
    })
}
pub(crate) fn axis(v: V, deg: f64) -> Q {
    let (s, c) = (deg.to_radians() * 0.5).sin_cos();
    Q(v * s, c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_goal_past_full_extension_or_inside_the_fold_limit_is_out_of_reach() {
        // upper arm 3 along +x, forearm 1 down: reach is 2..4 from the root
        let (root, mid, end) = (V::default(), V(3., 0., 0.), V(3., -1., 0.));
        let deficit = |goal| reach_deficit(root, mid, end, goal);
        assert_eq!(deficit(V(0., 3.5, 0.)), 0.);
        assert_eq!(deficit(V(0., 0., 2.)), 0.);
        assert_eq!(deficit(V(0., 0., 4.)), 0.);
        assert!((deficit(V(5., 0., 0.)) - 1.).abs() < 1e-12);
        assert!((deficit(V(0., 1.5, 0.)) - 0.5).abs() < 1e-12);
    }
}
