use super::*;
use crate::fail;

// Segment against the open interior of a clearance-expanded box.
pub(crate) fn hits(p: V, q: V, (a, b): &(V, V)) -> bool {
    let (mut enter, mut exit) = (0f64, 1f64);
    for k in 0..3 {
        let x = p.a()[k];
        let d = q.a()[k] - x;
        if d == 0. {
            if x <= a.a()[k] || x >= b.a()[k] {
                return false;
            }
        } else {
            let t = (a.a()[k] - x) / d;
            let s = (b.a()[k] - x) / d;
            enter = enter.max(t.min(s));
            exit = exit.min(t.max(s));
        }
    }
    enter < exit - 1e-12
}

pub(crate) fn detour(u: &UnitContext, path: Vec<V>, avoid: &J, gap: f64) -> R<Vec<V>> {
    let mut boxes = vec![];
    let pad = V(gap, gap, gap);
    for pair in avoid.items()? {
        let [a, b] = pair.items()? else {
            return fail("tube.avoid entries are [minXYZ,maxXYZ]");
        };
        let a = u.parse_vec3(a, "tube.avoid.min")?;
        let b = u.parse_vec3(b, "tube.avoid.max")?;
        if (0..3).any(|k| a.a()[k] >= b.a()[k]) {
            return fail("tube.avoid needs positive box dimensions");
        }
        boxes.push((a - pad, b + pad));
    }
    if boxes.is_empty() || boxes.len() > 32 || path.len() > 64 {
        return fail("tube.avoid needs 1..32 boxes and at most 64 waypoints");
    }
    let clear = |p, q| !boxes.iter().any(|b| hits(p, q, b));
    if path.iter().any(|&p| !clear(p, p)) {
        return fail("tube waypoint inside obstacle plus radius and clearance");
    }
    let mut result = vec![path[0]];
    for pair in path.windows(2) {
        let (p, q) = (pair[0], pair[1]);
        if clear(p, q) {
            result.push(q);
            continue;
        }
        let mut nodes = vec![p, q];
        for &(a, b) in &boxes {
            for k in 0..8 {
                let v = V::from(std::array::from_fn(|i| {
                    if k & (1 << i) == 0 {
                        a.a()[i]
                    } else {
                        b.a()[i]
                    }
                }));
                if clear(v, v) {
                    nodes.push(v);
                }
            }
        }
        let n = nodes.len();
        let mut best = vec![f64::INFINITY; n];
        let mut previous = vec![0; n];
        let mut done = vec![false; n];
        best[0] = 0.;
        loop {
            let Some(i) = (0..n)
                .filter(|&i| !done[i] && best[i].is_finite())
                .min_by(|&a, &b| best[a].total_cmp(&best[b]))
            else {
                return fail("tube.avoid: no corner route");
            };
            if i == 1 {
                break;
            }
            done[i] = true;
            for k in 0..n {
                let d = best[i] + (nodes[k] - nodes[i]).len();
                if !done[k] && d < best[k] && clear(nodes[i], nodes[k]) {
                    best[k] = d;
                    previous[k] = i;
                }
            }
        }
        let mut i = 1;
        let mut steps = vec![];
        while i != 0 {
            steps.push(nodes[i]);
            i = previous[i];
        }
        result.extend(steps.into_iter().rev());
    }
    Ok(result)
}
