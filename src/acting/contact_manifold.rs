//! Reuse two frames of segment bounds; never store the skeleton per frame.
use super::{
    Frame, Kind, Profile, flat,
    sweep::{Cap, hit},
};
use crate::math::V;
#[derive(Default)]
pub(super) struct Shell {
    segments: Vec<(Kind, Cap)>,
    prev: Vec<Cap>,
    wrists: [V; 2],
    pub pushes: [V; 2],
    bounds: Vec<Bound>,
}
fn moved(c: Cap, x: V) -> Cap {
    Cap {
        a: c.a + x,
        b: c.b + x,
        ..c
    }
}
impl Shell {
    pub(super) fn sample(&mut self, p: &super::super::Pose, profile: &Profile, scale: f64) {
        self.segments.clear();
        for part in &profile.parts {
            let c = Cap {
                a: p.bone(part.a),
                b: p.bone(part.b),
                r: part.r * scale,
            };
            if let Kind::Hand(s) = part.kind {
                self.wrists[s] = c.a;
            }
            self.segments.push((part.kind, c));
        }
    }
    pub(super) fn finish(&mut self, frame: &mut Frame, locked: [bool; 2]) {
        for (s, shift) in self.pushes.iter().copied().enumerate() {
            if !locked[s] && shift.len() > 1e-7 && frame.goals[s].is_none() {
                frame.goals[s] = Some((self.wrists[s] + frame.offset + shift, 1.));
            }
        }
        let f = *frame;
        self.prev.clear();
        for &(k, c) in &self.segments {
            let next = projected(self, f, k, c);
            self.prev.push(next);
        }
    }
}
fn arm(k: Kind) -> Option<usize> {
    match k {
        Kind::Hand(s) | Kind::Finger(s) | Kind::Fore(s) => Some(s),
        _ => None,
    }
}
fn projected(shell: &Shell, frame: Frame, kind: Kind, c: Cap) -> Cap {
    let mut cap = moved(c, frame.offset);
    if let Some(s) = arm(kind)
        && let Some((target, w)) = frame.goals[s]
    {
        let shift = (target - shell.wrists[s] - frame.offset) * w;
        if !matches!(kind, Kind::Fore(_)) {
            cap.a = cap.a + shift;
        }
        cap.b = cap.b + shift;
    }
    cap
}
struct Bound {
    c: Cap,
    old: Cap,
    kind: Kind,
    lo: V,
    hi: V,
}
impl Shell {
    fn prepare(&mut self, f: Frame, first: bool) {
        self.bounds.clear();
        for (i, &(kind, c)) in self.segments.iter().enumerate() {
            if !first && arm(kind).is_some() {
                continue;
            }
            let c = projected(self, f, kind, c);
            let old = self.prev.get(i).copied().unwrap_or(c);
            let r = c.r.max(old.r);
            let lo = |a: f64, b: f64, x: f64, y: f64| a.min(b).min(x.min(y)) - r;
            let hi = |a: f64, b: f64, x: f64, y: f64| a.max(b).max(x.max(y)) + r;
            let [a, b, x, y] = [c.a, c.b, old.a, old.b];
            self.bounds.push(Bound {
                c,
                old,
                kind,
                lo: V(
                    lo(a.0, b.0, x.0, y.0),
                    lo(a.1, b.1, x.1, y.1),
                    lo(a.2, b.2, x.2, y.2),
                ),
                hi: V(
                    hi(a.0, b.0, x.0, y.0),
                    hi(a.1, b.1, x.1, y.1),
                    hi(a.2, b.2, x.2, y.2),
                ),
            });
        }
    }
}
pub(super) fn project(
    shells: &mut [Shell],
    frames: &mut [Frame],
    i: usize,
    j: usize,
    axis: V,
    first: bool,
) -> V {
    let mut push = V::default();
    let mut pushes = [[V::default(); 2]; 2];
    shells[i].prepare(frames[i], first);
    shells[j].prepare(frames[j], first);
    let (a, b) = (&shells[i], &shells[j]);
    for x in &a.bounds {
        for y in &b.bounds {
            if x.lo.2 >= y.hi.2
                || x.hi.2 <= y.lo.2
                || x.lo.1 >= y.hi.1
                || x.hi.1 <= y.lo.1
                || x.lo.0 >= y.hi.0
                || x.hi.0 <= y.lo.0
            {
                continue;
            }
            let Some((n, d)) = hit(x.c, y.c, x.old, y.old) else {
                continue;
            };
            let (sa, sb) = (arm(x.kind), arm(y.kind));
            if sa.is_some() || sb.is_some() {
                if first {
                    let d = if sa.is_some_and(|s| frames[i].goals[s].is_none())
                        && sb.is_some_and(|s| frames[j].goals[s].is_none())
                    {
                        d * 0.5
                    } else {
                        d
                    };
                    for (k, side, id, dir) in [(0, sa, i, n), (1, sb, j, -n)] {
                        if let Some(s) = side
                            && frames[id].goals[s].is_none()
                            && pushes[k][s].len() < d
                        {
                            pushes[k][s] = dir * d;
                        }
                    }
                }
                continue;
            }
            let mut dir = flat(n);
            if dir.dot(axis) > 0. || dir.len() < 1e-6 {
                dir = -axis;
            }
            let correction = dir.unit() * d;
            if correction.dot(correction) > push.dot(push) {
                push = correction;
            }
        }
    }
    for (k, id) in [(0, i), (1, j)] {
        for side in 0..2 {
            let shift = pushes[k][side];
            if shift.dot(shift) > shells[id].pushes[side].dot(shells[id].pushes[side]) {
                shells[id].pushes[side] = shift;
            }
        }
    }
    push
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reciprocal_free_arms_share_the_correction_and_follow_the_final_root() {
        let mut hands = [Shell::default(), Shell::default()];
        for (s, x) in hands.iter_mut().zip([0., 0.15]) {
            let v = V(x, 0., 0.);
            s.wrists[0] = v;
            s.segments.push((Kind::Hand(0), Cap { a: v, b: v, r: 0.1 }));
        }
        let mut f = [Frame::default(); 2];
        project(&mut hands, &mut f, 0, 1, V(1., 0., 0.), true);
        for (s, step) in hands.iter_mut().zip(&mut f) {
            step.offset = V(0., 0., 0.3);
            s.finish(step, [false; 2]);
        }
        let (x, y) = (f[0].goals[0].unwrap().0, f[1].goals[0].unwrap().0);
        assert!(((x - y).len() - 0.2).abs() < 1e-8);
        assert_eq!(x.2, 0.3);
    }
}
