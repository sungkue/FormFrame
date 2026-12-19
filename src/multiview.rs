use crate::{
    R, fail,
    json::*,
    math::*,
    stages::{check_view_rate, points, projection, view_sources},
    timeline::median,
    tracks::{Tracks, fill, rate},
};
use std::path::Path;
type Pixel = Option<(f64, f64, f64)>;
struct Panel {
    name: String,
    p: Projection,
    passes: Vec<Vec<Vec<Pixel>>>, // pass, joint, source frame
    used: Vec<usize>,
    dropped: Vec<usize>,
}
pub(crate) fn solve(obs: &[(Projection, Pixel)]) -> Option<(V, f64)> {
    let mut normal = [V::default(); 3];
    let mut rhs = V::default();
    let mut count = 0;
    for (p, point) in obs {
        let Some((x, y, w)) = *point else { continue };
        count += 1;
        for (row, uv) in [(0, x), (1, y)] {
            let a = V(
                p[row][0] - uv * p[2][0],
                p[row][1] - uv * p[2][1],
                p[row][2] - uv * p[2][2],
            );
            let b = uv * p[2][3] - p[row][3];
            for (i, ai) in a.a().into_iter().enumerate() {
                normal[i] = normal[i] + a * (ai * w)
            }
            rhs = rhs + a * (b * w)
        }
    }
    let det = normal[0].dot(normal[1].cross(normal[2]));
    let scale = normal.iter().map(|v| v.len()).product::<f64>();
    if count < 2 || det.abs() < 1e-10 * scale.max(1e-12) {
        return None;
    }
    let v = M(normal, V::default()).inv_dir(rhs);
    let mut sq = 0.;
    for (p, point) in obs {
        if let Some((x, y, _)) = point {
            let dot = |r: usize| p[r][0] * v.0 + p[r][1] * v.1 + p[r][2] * v.2 + p[r][3];
            let z = dot(2);
            if z.abs() < 1e-12 {
                return None;
            }
            sq += (dot(0) / z - x).powi(2) + (dot(1) / z - y).powi(2)
        }
    }
    Some((v, (sq / count as f64).sqrt()))
}
fn robust(obs: &[(Projection, Pixel)], threshold: f64) -> (Option<(V, f64)>, usize) {
    let full = solve(obs);
    let Some((_, error)) = full else {
        return (full, 0);
    };
    if error <= threshold || obs.iter().filter(|r| r.1.is_some()).count() < 3 {
        return (full, 0);
    }
    let mut sample = obs.to_vec();
    let mut best = full;
    for (i, &ray) in obs.iter().enumerate() {
        if ray.1.is_none() {
            continue;
        }
        sample[i].1 = None;
        if let Some(p) = solve(&sample)
            && p.1 < best.unwrap().1
        {
            best = Some(p)
        }
        sample[i] = ray;
    }
    if best.unwrap().1 <= threshold || best.unwrap().1 < error * 0.5 {
        (best, 1)
    } else {
        (full, 0)
    }
}
fn pass_heights(panel: &Panel, pass: usize, f: usize, body: &[usize]) -> Option<Vec<f64>> {
    let p = panel.p;
    let h = |idx: usize| {
        panel.passes[pass][body[idx]][f]
            .map(|(_, y, _)| (y * p[2][3] - p[1][3]) / p[1][1])
            .unwrap_or(f64::NAN)
    };
    let mut v = (0..body.len()).map(h).collect::<Vec<_>>();
    let insufficient = if body.len() > 9 {
        v.iter().filter(|x| x.is_finite()).count() * 2 < body.len()
    } else {
        !v[0].is_finite()
            || !matches!(
                v[0].partial_cmp(&v[7].min(v[8])),
                Some(std::cmp::Ordering::Greater)
            )
    };
    if insufficient {
        return None;
    }
    for i in (1..body.len()).step_by(2) {
        if v[i] > v[i + 1] {
            v.swap(i, i + 1)
        }
    }
    Some(v)
}
fn generic_pick(panels: &[Panel], f: usize, gate: f64) -> Vec<Option<usize>> {
    if panels.iter().all(|p| p.passes.len() == 1) && panels.len() < 3 {
        return vec![Some(0); panels.len()];
    }
    let joints = panels[0].passes[0].len();
    let mut best = (usize::MAX, f64::INFINITY);
    let mut chosen = vec![None; panels.len()];
    for mut combination in 0..panels.iter().map(|p| p.passes.len()).product() {
        let candidates: Vec<_> = panels
            .iter()
            .map(|p| {
                let k = combination % p.passes.len();
                combination /= p.passes.len();
                k
            })
            .collect();
        for excluded in 0..=if panels.len() > 2 { panels.len() } else { 0 } {
            let mut costs = vec![];
            let mut absent = 0;
            for k in (0..joints).step_by((joints / 7).max(1)) {
                let obs: Vec<_> = panels
                    .iter()
                    .zip(&candidates)
                    .enumerate()
                    .filter(|(i, _)| excluded != i + 1)
                    .map(|(_, (p, &pass))| (p.p, p.passes[pass][k][f]))
                    .collect();
                if let Some((v, error)) = solve(&obs) {
                    let scale = median(
                        obs.iter()
                            .map(|(p, _)| {
                                let den = (p[2][0] * v.0 + p[2][1] * v.1 + p[2][2] * v.2 + p[2][3])
                                    .abs()
                                    .max(1e-9);
                                V(p[0][0], p[0][1], p[0][2]).len() / den
                            })
                            .collect(),
                    )
                    .unwrap_or(1.);
                    costs.push(error / scale.max(1e-9))
                } else {
                    absent += 1
                }
            }
            if costs.is_empty() {
                continue;
            }
            let score = (
                absent,
                median(costs).unwrap_or(f64::INFINITY) + if excluded > 0 { gate } else { 0. },
            );
            if score < best {
                best = score;
                chosen = candidates
                    .iter()
                    .enumerate()
                    .map(|(i, &c)| (excluded != i + 1).then_some(c))
                    .collect()
            }
        }
    }
    chosen
}
fn pick(panels: &mut [Panel], frame: usize, body: &[usize], gate: f64) -> Vec<Option<usize>> {
    if body.is_empty() {
        let chosen = generic_pick(panels, frame, gate);
        for (p, k) in panels.iter_mut().zip(&chosen) {
            if let Some(k) = k {
                p.used[*k] += 1
            } else {
                p.dropped.push(frame)
            }
        }
        return chosen;
    }
    let heights: Vec<_> = panels
        .iter()
        .map(|p| {
            (0..p.passes.len())
                .map(|i| pass_heights(p, i, frame, body))
                .collect::<Vec<_>>()
        })
        .collect();
    let choices = heights.iter().map(Vec::len).product::<usize>();
    let mut best = f64::INFINITY;
    let mut picked = vec![None; panels.len()];
    for mut c in 0..choices {
        let indices: Vec<_> = heights
            .iter()
            .map(|m| {
                let i = c % m.len();
                c /= m.len();
                i
            })
            .collect();
        let hs: Vec<_> = indices
            .iter()
            .enumerate()
            .map(|(p, &i)| heights[p][i].as_ref())
            .collect();
        if hs.iter().flatten().count() < 2 {
            continue;
        }
        let mids: Vec<_> = (0..body.len())
            .map(|j| median(hs.iter().flatten().map(|a| a[j]).collect()).unwrap_or(f64::NAN))
            .collect();
        let deviations: Vec<_> = hs
            .iter()
            .map(|h| {
                h.and_then(|a| {
                    let errors: Vec<_> = a.iter().zip(&mids).map(|(x, y)| (x - y).abs()).collect();
                    let hind = errors
                        .get(9..)
                        .and_then(|v| median(v.to_vec()))
                        .unwrap_or(0.);
                    median(errors).map(|overall| overall.max(hind))
                })
                .unwrap_or(f64::INFINITY)
            })
            .collect();
        let cost = deviations.iter().map(|d| d.min(2. * gate)).sum::<f64>();
        if cost < best {
            best = cost;
            picked = indices
                .into_iter()
                .zip(deviations)
                .map(|(i, d)| (d <= gate).then_some(i))
                .collect()
        }
    }
    for (p, i) in panels.iter_mut().zip(&picked) {
        match i {
            Some(k) => p.used[*k] += 1,
            None => p.dropped.push(frame),
        }
    }
    picked
}
fn clean_tracks(tracks: &mut Tracks, n: usize, fps: f64, units: f64) -> R<usize> {
    let mut repaired = 0;
    let mut speeds = vec![0f64; n];
    for line in tracks.values_mut() {
        let steps = line
            .windows(2)
            .map(|p| (p[1] - p[0]).len())
            .collect::<Vec<_>>();
        let threshold = (4. * median(steps.clone()).unwrap_or(0.)).max(0.04 / units);
        let good = line.iter().filter(|v| v.len().is_finite()).count();
        if good == 0 {
            continue;
        }
        if good > 3 {
            let mut cleaned = line.clone();
            for (i, d) in steps.iter().enumerate() {
                if *d > threshold {
                    cleaned[i + 1] = V(f64::NAN, 0., 0.)
                }
            }
            if cleaned.iter().filter(|v| v.len().is_finite()).count() >= 4 {
                *line = cleaned
            }
        }
        repaired += fill(line)?;
        for (i, s) in speeds.iter_mut().enumerate() {
            *s = s.max(
                (line[(i + 1).min(n - 1)] - line[i.saturating_sub(1)]).len() * fps * units * 0.5,
            )
        }
    }
    let mut sorted = speeds.clone();
    sorted.sort_by(f64::total_cmp);
    let p90 = sorted[(n - 1) * 9 / 10].max(1e-9);
    for line in tracks.values_mut() {
        if !line[0].len().is_finite() {
            continue;
        }
        let old = line.clone();
        for (i, v) in line.iter_mut().enumerate() {
            let sigma = 2.5 - 1.9 * (speeds[i] / p90).min(1.);
            let mut sum = V::default();
            let mut total = 0.;
            let lo = i.saturating_sub(8);
            let hi = (i + 8).min(n - 1);
            for (d_idx, &p_k) in old[lo..=hi].iter().enumerate() {
                let k = lo + d_idx;
                let w = (-0.5 * (i.abs_diff(k) as f64 / sigma).powi(2)).exp();
                sum = sum + p_k * w;
                total += w
            }
            *v = sum * (1. / total)
        }
    }
    Ok(repaired)
}
pub fn triangulate(j: &J) -> R<J> {
    let Views {
        keys,
        mut panels,
        n,
        fps,
        units,
        physical,
        gate,
    } = load_views(j)?;
    let index = |name: &str| keys.iter().position(|k| k == name);
    let animal = index("front_left_paw").is_some();
    let group: &[&str] = if animal {
        &[
            "nose",
            "front_left_thai",
            "front_right_thai",
            "back_left_thai",
            "back_right_thai",
            "front_left_knee",
            "front_right_knee",
            "front_left_paw",
            "front_right_paw",
            "back_left_knee",
            "back_right_knee",
            "back_left_paw",
            "back_right_paw",
        ]
    } else {
        &[
            "nose",
            "shoulder.L",
            "shoulder.R",
            "hip.L",
            "hip.R",
            "knee.L",
            "knee.R",
            "ankle.L",
            "ankle.R",
        ]
    };
    let mut body = group
        .iter()
        .map(|k| index(k))
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default();
    if panels.iter().any(|v| {
        let p = v.p;
        p[2][..3] != [0., 0., 0.]
            || p[1][0].abs() + p[1][2].abs() > p[1][1].abs() * 1e-4
            || p[1][1].abs() < 1e-8
    }) {
        body.clear()
    }
    // Guard exponential search independently from the size of each camera track.
    if panels
        .iter()
        .try_fold(1usize, |n, p| n.checked_mul(p.passes.len()))
        .is_none_or(|n| n > 729)
    {
        return fail("too many simultaneous detection candidates; choose detection_pass");
    }
    let lr = if j["left_axis"] != J::Null {
        V::from(j["left_axis"].numbers::<3>()?).unit()
    } else {
        panels
            .iter()
            .find(|p| p.name == "front")
            .map(|p| V(p.p[0][0], 0., p.p[0][2]).unit())
            .unwrap_or(V(0., 0., -1.))
    };
    if lr.len() < 0.9 {
        return fail("left_axis must be a nonzero world direction");
    }
    let pairs: Vec<_> = keys
        .iter()
        .enumerate()
        .filter_map(|(a, k)| {
            let other = if let Some(k) = k.strip_suffix(".L") {
                format!("{k}.R")
            } else if k.contains("left") {
                k.replace("left", "right")
            } else {
                return None;
            };
            Some((a, index(&other)?))
        })
        .collect();
    let mut results = vec![vec![None; n]; keys.len()];
    let threshold = j["error_px"].opt_f(4.)?;
    let mut dropped = 0;
    let mut sign = None;
    let mut swaps = 0;
    let mut anatomy = 0;
    for f in 0..n {
        crate::system::check_canceled()?;
        let pick = pick(&mut panels, f, &body, gate / units);
        let ray = |pi: usize, k: usize| {
            let p = &panels[pi];
            (p.p, pick[pi].and_then(|i| p.passes[i][k][f]))
        };
        for (k, row) in results.iter_mut().enumerate().take(keys.len()) {
            if !pairs.iter().any(|&(a, b)| a == k || b == k) {
                let (p, count) = robust(
                    &(0..panels.len()).map(|i| ray(i, k)).collect::<Vec<_>>(),
                    threshold,
                );
                row[f] = p;
                dropped += count;
            }
        }
        for &(a, b) in &pairs {
            let (mut x, mut y, mask, count) = fit_pair(a, b, ray, panels.len(), threshold);
            dropped += count;
            if mask != 0 {
                swaps += 1
            }
            if let (Some((l, _)), Some((r, _))) = (x, y) {
                let flip = if f > 0 && !keys[a].starts_with("hip.") {
                    if let (Some((pl, _)), Some((pr, _))) = (results[a][f - 1], results[b][f - 1]) {
                        (l - pr).len() + (r - pl).len() < (l - pl).len() + (r - pr).len()
                    } else {
                        (l - r).dot(lr) < 0.
                    }
                } else {
                    (l - r).dot(lr) < 0.
                };
                if flip {
                    std::mem::swap(&mut x, &mut y)
                }
            }
            results[a][f] = x;
            results[b][f] = y;
        }
        anatomy += repair_chains(&mut results, f, index, animal, lr, &mut sign);
        crate::tick()?;
    }
    let (mut tracks, errs, flags, rms) = reprojection_stats(&keys, results, threshold);
    let reliable = crate::observation::reliable(&tracks, n, fps).ok();
    let mut cal = obj([]);
    let mut cf = vec![];
    if reliable.is_some() && tracks.contains_key("nose") || j["calib_frames"] != J::Null {
        cf = crate::timeline::calibration(&tracks, j, n, 1)?;
        if j["calib_frames"] == J::Null
            && let Some([a, b]) = reliable
        {
            let mut restricted = tracks.clone();
            for line in restricted.values_mut() {
                line[..a].fill(V(f64::NAN, 0., 0.));
                line[b + 1..].fill(V(f64::NAN, 0., 0.));
            }
            cf = crate::timeline::calibration(&restricted, j, n, 1)?
        }
        for (k, line) in &tracks {
            if let Ok(v) = crate::timeline::center(line, &cf) {
                cal[k.as_str()] = nums(v.a())
            }
        }
    }
    let smoothing = j["smooth"].flag().unwrap_or(!body.is_empty());
    let repaired = if smoothing {
        clean_tracks(&mut tracks, n, fps, units)?
    } else {
        0
    };
    let joints = J::Obj(
        tracks
            .into_iter()
            .map(|(k, vs)| {
                (
                    k,
                    arr(vs.into_iter().map(|v| {
                        if v.len().is_finite() {
                            nums(v.a())
                        } else {
                            J::Null
                        }
                    })),
                )
            })
            .collect(),
    );
    let selection = J::Obj(
        panels
            .into_iter()
            .map(|p| {
                (
                    p.name,
                    obj([
                        ("pass_counts", arr(p.used.into_iter().map(num))),
                        ("dropped_frames", arr(p.dropped.into_iter().map(num))),
                    ]),
                )
            })
            .collect(),
    );
    // Most frames lost to cross-panel disagreement usually means the 2D joints are not in camera pixels
    // (H3 squares a 1280x720 start image to 768x768) or one panel's detector broke during the action.
    let covered = reliable.map_or(0, |s| s[1] + 1 - s[0]);
    let mut warnings = vec![];
    if covered * 2 < n {
        warnings.push(st(&format!(
            "reliable window covers {covered} of {n} frames; check that 2D joints use the camera image size (rescale videos resized by the generator) and inspect dropped_frames for a panel whose detector broke"
        )));
    }
    // the kept points' rms is held to the gate outlier views are dropped by (error_px, default 4 px,
    // the score reproj_error_px warn bound); no verdict without any measured point
    let fit = rms.map(|error| crate::dynamics::Convergence {
        error,
        tolerance: threshold,
    });
    warnings.extend(
        fit.and_then(|f| {
            f.warning(
                "triangulate reprojection rms",
                "px",
                "the kept rays still disagree, so check that the cameras (P_pixel) belong to these videos and the 2D joints use the camera image size",
            )
        })
        .map(|w| st(&w)),
    );
    Ok(obj([
        ("warnings", arr(warnings)),
        ("reprojection_rms_px", rms.map_or(J::Null, J::Num)),
        (
            "target_reached",
            fit.map_or(J::Null, |f| J::Bool(f.converged())),
        ),
        ("space", st("gltf_y_up")),
        (
            "tracking_status",
            st(if reliable.is_some() {
                "observed"
            } else {
                "insufficient"
            }),
        ),
        (
            "unit_basis",
            st(if physical {
                "physical"
            } else {
                "relative_stature"
            }),
        ),
        (
            "reliable_range",
            reliable.map_or(J::Null, |s| arr(s.map(num))),
        ),
        ("fps", J::Num(fps)),
        ("meters_per_unit", J::Num(units)),
        ("frames", num(n)),
        ("joints", joints),
        ("calib", if cf.is_empty() { J::Null } else { cal }),
        ("calib_frame", arr(cf.into_iter().map(num))),
        ("panel_selection", selection),
        ("panel_swaps", num(swaps)),
        ("chain_flips", num(anatomy)),
        ("outlier_views_dropped", num(dropped)),
        ("repaired_points", num(repaired)),
        ("reprojection", errs),
        ("flagged", arr(flags)),
    ]))
}

fn left_axis(forward: Option<V>, fallback: V, sign: &mut Option<f64>) -> V {
    forward
        .map(|v: V| V::Y.cross(v))
        .filter(|a| a.len() > 1e-8)
        .map_or(fallback, |a| {
            a.unit() * *sign.get_or_insert(if a.dot(fallback) < 0. { -1. } else { 1. })
        })
}

struct Views {
    keys: Vec<String>,
    panels: Vec<Panel>,
    n: usize,
    fps: f64,
    units: f64,
    physical: bool,
    gate: f64,
}
fn load_views(j: &J) -> R<Views> {
    let source = view_sources(j)?;
    let entries = source.obj()?;
    if !(2..=8).contains(&entries.len()) {
        return fail("triangulate needs 2..8 cameras");
    }
    let cams = crate::input_doc(j, "cameras")?;
    let physical = j["meters_per_unit"] != J::Null
        || cams["meters_per_unit"] != J::Null
        || j["subject_height_m"] != J::Null;
    let camera_height = cams["height"].opt_f(1.)?.max(1e-6);
    let units = j["meters_per_unit"].opt_f(
        cams["meters_per_unit"]
            .opt_f(j["subject_height_m"].opt_f(camera_height)? / camera_height)?,
    )?;
    let gate = j["panel_gate_m"].opt_f(if physical { 0.05 } else { 0.03 * camera_height })?;
    if units <= 0. || gate <= 0. {
        return fail("positive meters_per_unit and panel_gate_m required");
    }
    let mut keys = vec![];
    let mut panels = vec![];
    let mut frames = None;
    let mut source_rate = None;
    let mut cells = 0usize;
    for (name, src) in entries {
        let c = cams["panels"]
            .items()?
            .iter()
            .find(|p| p["name"].s().ok() == Some(name))
            .ok_or("view missing from cameras")?;
        let p = projection(c, cams["H"].f()?)?;
        let data = if let Ok(path) = src.s() {
            crate::landmarks::candidates(Path::new(path), j, true)?
        } else {
            vec![src.clone()]
        };
        let mut passes = vec![];
        for d in data {
            let obj = d["joints"].obj()?;
            if keys.is_empty() {
                keys = obj.keys().cloned().collect()
            }
            if keys.is_empty() || keys.len() != obj.len() {
                return fail("inconsistent joint schema");
            }
            check_view_rate(&mut source_rate, &d)?;
            let mut pass = vec![];
            for key in &keys {
                let row = d["joints"][key.as_str()].items()?;
                let n = row.len();
                if n == 0 || frames.is_some_and(|v| v != n) {
                    return fail(&format!(
                        "view '{name}' joint '{key}': {n} frames; every view and joint needs the same frame count, at least 1"
                    ));
                }
                cells = cells.saturating_add(n);
                crate::dynamics::check_track_size(
                    "triangulate observations",
                    cells as f64,
                    std::mem::size_of::<Pixel>(),
                    "trim frames, joints or views",
                )?;
                frames = Some(n);
                pass.push(row.iter().map(points).collect::<R<Vec<_>>>()?)
            }
            passes.push(pass)
        }
        panels.push(Panel {
            name: name.clone(),
            p,
            used: vec![0; passes.len()],
            passes,
            dropped: vec![],
        })
    }
    let n = frames.ok_or("empty observations")?;
    let fps = rate(&j["fps"], source_rate.unwrap_or(30.))?;
    Ok(Views {
        keys,
        panels,
        n,
        fps,
        units,
        physical,
        gate,
    })
}

fn repair_chains(
    results: &mut [Vec<Option<(V, f64)>>],
    f: usize,
    index: impl Fn(&str) -> Option<usize>,
    animal: bool,
    lr: V,
    sign: &mut Option<f64>,
) -> usize {
    let mut anatomy = 0;
    let pos = |k: &str| results[index(k)?][f].map(|p| p.0);
    let forward = || Some(pos("neck_base")? - pos("back_end")?);
    let shoulders = || {
        Some(
            pos("front_left_thai")? + pos("front_right_thai")?
                - pos("back_left_thai")?
                - pos("back_right_thai")?,
        )
    };
    let lr = if animal {
        left_axis(forward().or_else(shoulders), lr, sign)
    } else {
        lr
    };
    for (node, parent) in [
        ("shoulder", ""),
        ("elbow", "shoulder"),
        ("wrist", "elbow"),
        ("pinky", "wrist"),
        ("index", "wrist"),
        ("thumb", "wrist"),
        ("hip", ""),
        ("knee", "hip"),
        ("ankle", "knee"),
        ("heel", "ankle"),
        ("toe", "ankle"),
        ("front_{}_thai", ""),
        ("front_{}_knee", "front_{}_thai"),
        ("front_{}_paw", "front_{}_knee"),
        ("back_{}_thai", ""),
        ("back_{}_knee", "back_{}_thai"),
        ("back_{}_paw", "back_{}_knee"),
    ] {
        let ids = |s: &str| {
            if s.contains("{}") {
                Some((
                    index(&s.replace("{}", "left"))?,
                    index(&s.replace("{}", "right"))?,
                ))
            } else {
                Some((index(&format!("{s}.L"))?, index(&format!("{s}.R"))?))
            }
        };
        let Some((a, b)) = ids(node) else { continue };
        let (Some((l, _)), Some((r, _))) = (results[a][f], results[b][f]) else {
            continue;
        };
        let flip = if parent.is_empty() {
            (l - r).dot(lr) < 0.
        } else if let Some((i, k)) = ids(parent) {
            if let (Some((pl, _)), Some((pr, _))) = (results[i][f], results[k][f]) {
                (l - pr).len() + (r - pl).len() < (l - pl).len() + (r - pr).len()
            } else {
                false
            }
        } else {
            false
        };
        if flip {
            let tmp = results[a][f];
            results[a][f] = results[b][f];
            results[b][f] = tmp;
            anatomy += 1
        }
    }
    anatomy
}

type PairFitResult = (Option<(V, f64)>, Option<(V, f64)>, usize, usize);

fn fit_pair(
    a: usize,
    b: usize,
    ray: impl Fn(usize, usize) -> (Projection, Pixel),
    panels: usize,
    threshold: f64,
) -> PairFitResult {
    let mut dropped = 0;
    let mut best = (usize::MAX, f64::INFINITY);
    let mut chosen = (None, None, 0);
    let obs = |mask: usize, flip: bool| {
        (0..panels)
            .map(|i| {
                ray(
                    i,
                    if (((mask << 1) >> i) & 1 != 0) ^ flip {
                        b
                    } else {
                        a
                    },
                )
            })
            .collect::<Vec<_>>()
    };
    // Complementary masks have identical residuals. Resolve global identity after fitting.
    for mask in 0..1usize << (panels - 1) {
        let x = solve(&obs(mask, false));
        let y = solve(&obs(mask, true));
        let cost = (
            usize::from(x.is_none()) + usize::from(y.is_none()),
            x.map_or(0., |v| v.1) + y.map_or(0., |v| v.1),
        );
        if cost < best {
            best = cost;
            chosen = (x, y, mask)
        }
    }
    let (mut x, mut y, mut mask) = chosen;
    if x.is_some_and(|p| p.1 > threshold) || y.is_some_and(|p| p.1 > threshold) {
        let mut best_fit = (usize::MAX, usize::MAX, usize::MAX, f64::INFINITY);
        for candidate in 0..1usize << (panels - 1) {
            let (l, dl) = robust(&obs(candidate, false), threshold);
            let (r, dr) = robust(&obs(candidate, true), threshold);
            let errors = [l, r].map(|p| p.map_or(0., |v| v.1));
            let cost = (
                usize::from(l.is_none()) + usize::from(r.is_none()),
                errors.iter().filter(|e| **e > threshold).count(),
                dl + dr,
                errors.iter().sum(),
            );
            if cost < best_fit {
                best_fit = cost;
                x = l;
                y = r;
                mask = candidate
            }
        }
        dropped += best_fit.2;
    }
    (x, y, mask, dropped)
}

fn reprojection_stats(
    keys: &[String],
    results: Vec<Vec<Option<(V, f64)>>>,
    threshold: f64,
) -> (Tracks, J, Vec<J>, Option<f64>) {
    let mut tracks = Tracks::new();
    let mut errs = obj([]);
    let mut flags = vec![];
    let (mut all_sq, mut all_n) = (0., 0usize);

    for (key, line) in keys.iter().zip(results) {
        let mut sum = 0.;
        let mut values = vec![];
        let mut per = vec![];
        tracks.insert(
            key.clone(),
            line.iter()
                .map(|v| v.map_or(V(f64::NAN, 0., 0.), |v| v.0))
                .collect(),
        );
        for (f, v) in line.into_iter().enumerate() {
            let err = v.map(|v| v.1);
            per.push(err.map_or(J::Null, J::Num));
            if let Some(e) = err {
                sum += e * e;
                values.push(e)
            }
            if err.is_none_or(|e| e > threshold) {
                let mut flag = obj([("joint", st(key)), ("frame", num(f))]);
                if let Some(e) = err {
                    flag["error_px"] = J::Num(e)
                } else {
                    flag["reason"] = st("insufficient rays")
                }
                flags.push(flag)
            }
        }
        values.sort_by(f64::total_cmp);
        let m = values.len();
        all_sq += sum;
        all_n += m;
        let stat = |q: usize| {
            values
                .get(m.saturating_sub(1) * q / 100)
                .copied()
                .map_or(J::Null, J::Num)
        };
        errs[key.as_str()] = obj([
            (
                "rms_px",
                if m == 0 {
                    J::Null
                } else {
                    J::Num((sum / m as f64).sqrt())
                },
            ),
            ("measured", num(m)),
            ("max_px", stat(100)),
            ("median_px", stat(50)),
            ("p90_px", stat(90)),
            ("per_frame_px", arr(per)),
        ]);
    }
    let rms = (all_n > 0).then(|| (all_sq / all_n as f64).sqrt());
    (tracks, errs, flags, rms)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn synchronized_frames_need_matching_rates_and_nonnegative_tolerance() {
        let mut j = parse(
            br#"{"op":"sync-check","views":{
            "a":{"fps":25,"joints":{"p":[[0,1],[0,0],[0,1]]}},
            "b":{"fps":50,"joints":{"p":[[0,1],[0,0],[0,1]]}}},
            "events":[{"joint":"p","kind":"apex"}],"tolerance_f":0}"#,
        )
        .unwrap();
        assert!(
            crate::stages::sync(&j)
                .unwrap_err()
                .to_string()
                .contains("frame rates")
        );
        j["views"]["b"]["fps"] = num(25);
        assert_eq!(crate::stages::sync(&j).unwrap()["status"], st("pass"));
        let mut tri = parse(
            br#"{"op":"triangulate","views":"views.json","cameras":"cameras.json","error_px":0}"#,
        )
        .unwrap();
        crate::validate::request_template(&tri).unwrap();
        tri["error_px"] = J::Num(-1.);
        assert!(
            crate::validate::request_template(&tri)
                .unwrap_err()
                .to_string()
                .contains("error_px")
        );
    }
    #[test]
    fn axis_follows_turn_and_falls_back_without_heading() {
        let x = V(1., 0., 0.);
        let mut sign = None;
        assert_eq!(left_axis(None, x, &mut sign).0, 1.);
        assert_eq!(left_axis(Some(V(0., 0., -2.)), x, &mut sign).0, 1.);
        assert_eq!(left_axis(Some(V(0., 0., 2.)), x, &mut sign).0, -1.);
    }
    #[test]
    fn leave_one_out_recovers_consistent_pair() {
        let rays = [(1., 0., 2., 3.), (0., 1., 4., 3.), (1., 1., 60., 90.)].map(|(x, z, u, v)| {
            (
                [[x, 0., z, 0.], [0., 1., 0., 0.], [0., 0., 0., 1.]],
                Some((u, v, 1.)),
            )
        });
        let (point, dropped) = robust(&rays, 0.01);
        assert_eq!(dropped, 1);
        assert!((point.unwrap().0 - V(2., 3., 4.)).len() < 1e-9);
    }
}
