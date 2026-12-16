use crate::{R, fail, json::*, math::*, model::*};
pub(crate) fn turn(m: &Model, p: &mut [Tr], w: &crate::model::World, bone: usize, delta: Q) {
    let parent = m.parent[bone].map_or(Q::default(), |i| w[i].decomp().q);
    p[bone].q = (parent.inv() * delta * parent * p[bone].q).unit()
}
// Direct chains need only three updated transforms. Keep a full evaluation for helper joints.
fn refresh(m: &Model, p: &[Tr], w: &mut World, [a, b, c]: [usize; 3]) {
    if m.parent[b] != Some(a) || m.parent[c] != Some(b) {
        *w = m.world(p);
        return;
    }
    let root = p[a].mat();
    w[a] = m.parent[a].map_or(root, |i| w[i].mul(root));
    w[b] = w[a].mul(p[b].mat());
    w[c] = w[b].mul(p[c].mat());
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
/// Two-bone solve (rotations only); returns the goal's [`reach_deficit`], how far the chain end
/// stays off a goal it cannot reach.
pub fn ik(m: &Model, p: &mut [Tr], ids: [usize; 3], goal: V, pole: V, prefer_pole: bool) -> f64 {
    solve_chain(m, p, ids, goal, pole, prefer_pole, None)
}

/// Acting keeps the authored local wrist angle. A palm offset extends the second link
/// to the grasp point. Explicit IK and foot locks keep their world orientation.
pub(crate) fn arm_ik(
    m: &Model,
    p: &mut [Tr],
    ids: [usize; 3],
    goal: V,
    pole: V,
    prefer_pole: bool,
) -> f64 {
    solve_chain(m, p, ids, goal, pole, prefer_pole, Some(V::default()))
}

pub(crate) fn solve_chain(
    m: &Model,
    p: &mut [Tr],
    ids: [usize; 3],
    goal: V,
    pole: V,
    prefer_pole: bool,
    tip: Option<V>,
) -> f64 {
    let mut world = m.world(p);
    solve_prepared(m, p, ids, goal, (pole, prefer_pole), tip, &mut world)
}

// Only chain transforms are refreshed. Other nodes in this scratch pose
// are stale until the next whole-body evaluation.
pub(crate) fn solve_prepared(
    m: &Model,
    p: &mut [Tr],
    ids: [usize; 3],
    goal: V,
    (pole, prefer_pole): (V, bool),
    tip: Option<V>,
    w: &mut World,
) -> f64 {
    let [a, b, c] = ids;
    let (x, y, z) = (w[a].1, w[b].1, w[c].pt(tip.unwrap_or_default()));
    let deficit = reach_deficit(x, y, z, goal);
    let keep = tip.is_none().then(|| w[c].decomp().q);
    let (l, h) = ((y - x).len(), (z - y).len());
    if l.min(h) < 1e-9 {
        return deficit;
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
    let base = m.parent[a].map_or(Tr::default().mat(), |i| w[i]);
    p[a].q = (Q::arc(base.inv_dir(y - x), base.inv_dir(elbow - x)) * p[a].q).unit();
    refresh(m, p, w, ids);
    let parent = m.parent[b].map_or(Tr::default().mat(), |i| w[i]);
    let from = parent.inv_dir(w[c].pt(tip.unwrap_or_default()) - w[b].1);
    let to = parent.inv_dir(x + d * dist - w[b].1);
    p[b].q = (Q::arc(from, to) * p[b].q).unit();
    refresh(m, p, w, ids);
    if let Some(keep) = keep {
        turn(m, p, w, c, keep * w[c].decomp().q.inv());
    }
    deficit
}

/// Reach deficits up to this (m) are float noise: [`ik`] stops 1e-10 short of full extension.
const REACH_SLACK_M: f64 = 1e-9;

/// How far (m) `goal` lies outside what the two-bone chain `root`-`mid`-`end` can reach: past full
/// extension or inside its fold limit |upper - lower|. [`ik`] clamps there (no bone stretch), so the
/// chain end misses the goal by this much whatever runs after it.
pub(crate) fn reach_deficit(root: V, mid: V, end: V, goal: V) -> f64 {
    let (l, h, d) = ((mid - root).len(), (end - mid).len(), (goal - root).len());
    (d - (l + h)).max((l - h).abs() - d).max(0.)
}

/// One IK goal's out-of-reach frames: the worst [`reach_deficit`] and the frames it exceeded
/// [`REACH_SLACK_M`] on.
#[derive(Clone, Debug, Default)]
pub(crate) struct ReachMiss {
    pub max: f64,
    pub frames: Vec<usize>,
}
impl ReachMiss {
    pub(crate) fn add(&mut self, frame: usize, deficit: f64) {
        if deficit > REACH_SLACK_M {
            self.max = self.max.max(deficit);
            self.frames.push(frame);
        }
    }
    /// The out-of-reach frames as ranges ("5-12,20"); None when the goal was always in reach.
    pub(crate) fn ranges(&self) -> Option<String> {
        (!self.frames.is_empty()).then(|| crate::gate::merge_frames(&self.frames))
    }
    /// `target_reached` (no frame clamped) on an `ik_report` row (shot, clip-edit and retarget
    /// `ik_targets`, clip-edit `keyposes[].ik` and `reach_ik`); when clamped also
    /// `unreachable_deficit_m` / `unreachable_frames`. Returns the frame ranges when clamped.
    pub(crate) fn fill(&self, row: &mut J) -> Option<String> {
        row["target_reached"] = J::Bool(self.frames.is_empty());
        let frames = self.ranges()?;
        row["unreachable_deficit_m"] = J::Num(self.max);
        row["unreachable_frames"] = st(&frames);
        Some(frames)
    }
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
