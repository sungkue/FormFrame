use crate::{R, fail, json::*, math::*, tracks::Tracks};

pub fn median(mut values: Vec<f64>) -> Option<f64> {
    values.retain(|v| v.is_finite());
    values.sort_by(f64::total_cmp);
    let n = values.len();
    (n > 0).then(|| (values[(n - 1) / 2] + values[n / 2]) * 0.5)
}
pub fn pair(value: &J) -> R<[usize; 2]> {
    let a = value.items()?;
    if a.len() != 2 {
        return fail("expected inclusive [first,last] frames");
    }
    let pair = [a[0].u()?, a[1].u()?];
    if pair[0] > pair[1] {
        return fail("first frame exceeds last frame");
    }
    Ok(pair)
}
// Keep source indices through cutting. A fractional sample crossing a cut interpolates its two retained neighbours.
pub fn timeline(j: &J, n: usize, srcfps: f64, fps: f64) -> R<(Vec<usize>, Vec<f64>)> {
    let anchors = j["retime"].list()?;
    let span = if j["source_range"] != J::Null {
        pair(&j["source_range"])?
    } else if let (Some(a), Some(b)) = (anchors.first(), anchors.last()) {
        [
            a.items()?.first().ok_or("empty retime anchor")?.u()?,
            b.items()?.first().ok_or("empty retime anchor")?.u()?,
        ]
    } else {
        [0, n - 1]
    };
    if span[1] >= n || span[0] > span[1] {
        return fail("source_range/retime outside the actual source frames");
    }
    let mut keep = vec![true; n];
    for cut in j["cut"].list()? {
        let [a, b] = pair(cut)?;
        if b >= n {
            return fail("cut outside source");
        }
        keep[a..=b].fill(false)
    }
    let keep: Vec<_> = (span[0]..=span[1]).filter(|i| keep[*i]).collect();
    if keep.is_empty() {
        return fail("cut removed the entire source");
    }
    let keys = if j["retime"] == J::Null {
        J::Null
    } else {
        arr(anchors
            .iter()
            .map(|a| -> R<J> {
                let p = a.items()?;
                if p.len() != 2 {
                    return fail("retime needs [source,output]");
                }
                let i = keep
                    .binary_search(&p[0].u()?)
                    .map_err(|_| "retime anchor is outside source_range or inside a cut")?;
                Ok(arr([num(i), num(p[1].u()?)]))
            })
            .collect::<R<Vec<_>>>()?)
    };
    let times = time_map(&keys, &j["curves"], keep.len(), srcfps, fps)?;
    Ok((keep, times))
}
pub fn calibration(tracks: &Tracks, j: &J, n: usize, up: usize) -> R<Vec<usize>> {
    if j["calib_frames"] != J::Null {
        let [a, b] = pair(&j["calib_frames"])?;
        if b >= n {
            return fail("calib_frames outside original source");
        }
        return Ok((a..=b).collect());
    }
    let limit = j["calib_count"].opt_u(8)?;
    if limit == 0 {
        return fail("calib_count must be positive");
    }
    if tracks.contains_key("front_left_paw") {
        let [a, b] = crate::observation::reliable(tracks, n, 30.)?;
        return Ok((a..=b)
            .filter(|&i| {
                tracks.values().filter(|v| v[i].len().is_finite()).count() * 2 >= tracks.len()
            })
            .take(limit)
            .collect());
    }
    let (Some(head), Some(l), Some(r)) = (
        tracks.get("nose").or(tracks.get("neck_base")),
        tracks.get("ankle.L").or(tracks.get("front_left_paw")),
        tracks.get("ankle.R").or(tracks.get("front_right_paw")),
    ) else {
        let [a, b] = crate::observation::reliable(tracks, n, 30.)?;
        return Ok((a..=b).take(limit).collect());
    };
    let heights: Vec<_> = (0..n)
        .map(|f| head[f].a()[up] - l[f].a()[up].min(r[f].a()[up]))
        .collect();
    let mut ranked: Vec<_> = heights
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v > 0.)
        .collect();
    ranked.sort_by(f64::total_cmp);
    if ranked.is_empty() {
        return fail("no upright source frame; specify calib_frames or check axes");
    }
    let min = ranked[((ranked.len() - 1) as f64 * 0.95).round() as usize] * 0.95;
    Ok((0..n).filter(|&i| heights[i] >= min).take(limit).collect())
}
pub fn center(line: &[V], frames: &[usize]) -> R<V> {
    let axis = |k: usize| {
        median(
            frames
                .iter()
                .filter(|&&i| line[i].len().is_finite())
                .map(|&i| line[i].a()[k])
                .collect(),
        )
        .ok_or("joint absent throughout calibration interval")
    };
    Ok(V(axis(0)?, axis(1)?, axis(2)?))
}
pub fn smooth_rotations(
    poses: &mut [Vec<Tr>],
    sigma: f64,
    hit: Option<usize>,
    protect: usize,
) -> R<()> {
    if sigma < 0. {
        return fail(&format!(
            "rotation smoothing sigma {sigma} (rotation_sigma / smooth_sigma): expected >= 0"
        ));
    }
    if let Some(h) = hit.filter(|&h| h >= poses.len()) {
        return fail(&format!(
            "hit_frame {h}: expected below the {} output frames",
            poses.len()
        ));
    }
    if sigma == 0. {
        return Ok(());
    }
    // a window past the clip length adds nothing
    let radius = ((sigma * 3.).ceil() as usize).min(poses.len());
    // Only one bone's input curve is copied at a time.
    for id in 0..poses[0].len() {
        let input: Vec<_> = poses.iter().map(|p| p[id].q).collect();
        let mut filtered = Vec::with_capacity(input.len());
        for i in 0..input.len() {
            let mut xyz = V::default();
            let mut w = 0.;
            for k in i.saturating_sub(radius)..=(i + radius).min(input.len() - 1) {
                let sign = if input[i].dot(input[k]) < 0. { -1. } else { 1. };
                let weight = sign * (-0.5 * (k.abs_diff(i) as f64 / sigma).powi(2)).exp();
                xyz = xyz + input[k].0 * weight;
                w += input[k].1 * weight
            }
            filtered.push(Q(xyz, w).unit());
        }
        for (i, p) in poses.iter_mut().enumerate() {
            let mut q = filtered[i];
            if let Some(h) = hit {
                let lo = h.saturating_sub(protect);
                let hi = h.saturating_add(protect).min(input.len() - 1);
                let anchor = i.clamp(lo, hi);
                if i == anchor {
                    q = input[i]
                } else {
                    let weight = (-0.5 * (i.abs_diff(anchor) as f64 / sigma).powi(2)).exp();
                    q = (Q::default().slerp(input[anchor] * filtered[anchor].inv(), weight) * q)
                        .unit()
                }
            }
            p[id].q = q;
        }
    }
    Ok(())
}
pub fn smoothstep(u: f64) -> f64 {
    let u = u.clamp(0., 1.);
    u * u * (3. - 2. * u)
}

// The measured event is the displacement ending at a frame. Pin both ends of that interval.
pub fn align_peak(
    m: &crate::model::Model,
    poses: &mut Vec<Vec<Tr>>,
    times: &mut Vec<f64>,
    bone: usize,
    goal: usize,
) -> R<usize> {
    let n = times.len();
    if goal == 0 || goal >= n - 1 {
        return Ok(goal);
    }
    let end = (goal + ((n - 1) / 4).max(3)).min(n - 1);
    let peak = |ps: &[Vec<Tr>]| {
        let pts: Vec<_> = ps[..=end].iter().map(|p| m.world(p)[bone].1).collect();
        (1..=end)
            .max_by(|&a, &b| {
                (pts[a] - pts[a - 1])
                    .len()
                    .total_cmp(&(pts[b] - pts[b - 1]).len())
            })
            .unwrap_or(0)
    };
    let measured = peak(poses);
    if measured == goal || measured == 0 || measured >= n - 1 {
        return Ok(measured);
    }
    let key = |i: usize| {
        if i == 0 {
            0.
        } else if goal > 1 && i < goal {
            (measured - 1) as f64 * i as f64 / (goal - 1) as f64
        } else if i == goal {
            measured as f64
        } else {
            measured as f64 + (n - 1 - measured) as f64 * (i - goal) as f64 / (n - 1 - goal) as f64
        }
    };
    let mut out = Vec::with_capacity(n);
    let mut new_time = Vec::with_capacity(n);
    for i in 0..n {
        let u = key(i);
        let k = u.floor() as usize;
        let z = (k + 1).min(n - 1);
        let f = u.fract();
        out.push(
            poses[k]
                .iter()
                .zip(&poses[z])
                .map(|(a, b)| Tr {
                    t: a.t.lerp(b.t, f),
                    q: a.q.slerp(b.q, f),
                    s: a.s.lerp(b.s, f),
                })
                .collect(),
        );
        new_time.push(times[k] + (times[z] - times[k]) * f)
    }
    let revised = peak(&out);
    if goal.abs_diff(revised) < goal.abs_diff(measured) {
        *poses = out;
        *times = new_time;
        Ok(revised)
    } else {
        Ok(measured)
    }
}

pub fn time_map(keys: &J, curves: &J, n: usize, source_fps: f64, fps: f64) -> R<Vec<f64>> {
    let keys = if *keys == J::Null {
        if n == 1 {
            return Ok(vec![0.]);
        }
        vec![
            [0, 0],
            [
                n - 1,
                (((n - 1) as f64 * fps / source_fps).round() as usize).max(1),
            ],
        ]
    } else {
        keys.items()?
            .iter()
            .map(|a| {
                let s = a.items()?;
                if s.len() != 2 {
                    return fail("retime key is [source,output]");
                }
                Ok([s[0].u()?, s[1].u()?])
            })
            .collect::<R<Vec<_>>>()?
    };
    if keys.first() != Some(&[0, 0])
        || keys.last().is_none_or(|k| k[0] != n - 1)
        || keys
            .windows(2)
            .any(|p| p[1][0] <= p[0][0] || p[1][1] <= p[0][1])
    {
        return fail("retime must cover source from zero with increasing integer frame anchors");
    };
    let last = keys.last().map_or(0, |k| k[1]);
    // up to the old frame limit as before; past it the output times must fit the memory budget
    if last > crate::validate::MAX_FRAMES {
        crate::dynamics::check_track_size(
            "retime output frames",
            (last + 1) as f64,
            std::mem::size_of::<f64>(),
            "lower the last retime output frame or fps",
        )?;
    }
    let mut times = vec![0.];
    let curves = curves.list()?;
    if !curves.is_empty() && curves.len() != keys.len() - 1 {
        return fail("supply one curve per retime segment");
    }
    for (seg, pair) in keys.windows(2).enumerate() {
        let [a, b] = [pair[0], pair[1]];
        for t in a[1] + 1..=b[1] {
            let u = ease_open(
                curves.get(seg).unwrap_or(&J::Null),
                (t - a[1]) as f64 / (b[1] - a[1]) as f64,
            )?;
            let source = a[0] as f64 + u * (b[0] - a[0]) as f64;
            // an overshooting curve (Bezier y outside 0..1) may not sample past the kept source
            if !(0.0..=(n - 1) as f64).contains(&source) {
                return fail(&format!(
                    "curves[{seg}]: output frame {t} maps to source frame {source:.2}, outside the kept source 0..={}",
                    n - 1
                ));
            }
            times.push(source)
        }
    }
    Ok(times)
}
/// Timing curve whose value stays in 0..1, for fields with a bounded range (lights, opacity, camera).
pub fn ease(mode: &J, u: f64) -> R<f64> {
    curve(mode, u, false)
}
/// Timing curve whose Bezier y handles may leave 0..1, so the value overshoots: for poses and for
/// callers that check the result themselves.
pub fn ease_open(mode: &J, u: f64) -> R<f64> {
    curve(mode, u, true)
}
// Cubic Bezier timing: invert the monotone x curve so handle x is measured in time, not in curve parameter.
fn curve(mode: &J, u: f64, overshoot: bool) -> R<f64> {
    if !(0.0..=1.0).contains(&u) {
        return fail("invalid phase");
    }
    let handles = if let Ok(s) = mode.s() {
        match s {
            "linear" => return Ok(u),
            "hold" | "step" => return Ok(if u == 1. { 1. } else { 0. }),
            "ease_in" => [0.42, 0., 1., 1.],
            "ease_out" => [0., 0., 0.58, 1.],
            "ease_in_out" => [0.42, 0., 0.58, 1.],
            _ => {
                return fail(&format!(
                    "unknown timing curve '{s}'; accepted: linear, hold, step, ease_in, ease_out, ease_in_out, or Bezier [x1,y1,x2,y2]"
                ));
            }
        }
    } else if *mode == J::Null {
        return Ok(u);
    } else {
        mode.numbers::<4>()?
    };
    // x is time and must stay monotone; y is the value
    let [x1, y1, x2, y2] = handles;
    if !(0.0..=1.0).contains(&x1) || !(0.0..=1.0).contains(&x2) || x1 > x2 {
        return fail(&format!(
            "Bezier handles [{x1},{y1},{x2},{y2}]: expected 0 <= x1 <= x2 <= 1"
        ));
    }
    if !overshoot && [y1, y2].iter().any(|y| !(0.0..=1.0).contains(y)) {
        return fail(&format!(
            "Bezier handles [{x1},{y1},{x2},{y2}]: y1 and y2 outside 0..1 overshoot the value, which this field's range does not allow (pose curves accept it)"
        ));
    }
    if u == 0. || u == 1. {
        return Ok(u);
    }
    let bez = |t: f64, a: f64, b: f64| {
        3. * (1. - t) * (1. - t) * t * a + 3. * (1. - t) * t * t * b + t * t * t
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..28 {
        let t = (lo + hi) * 0.5;
        if bez(t, x1, x2) < u { lo = t } else { hi = t }
    }
    Ok(bez((lo + hi) * 0.5, y1, y2))
}

#[cfg(test)]
mod step_tests {
    #[test]
    fn step_changes_at_endpoint() {
        let c = crate::json::st("step");
        for (t, want) in [(0., 0.), (0.999, 0.), (1., 1.)] {
            assert_eq!(super::ease(&c, t).unwrap(), want);
        }
    }
}
