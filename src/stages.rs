use crate::{
    R, fail,
    json::*,
    math::*,
    model::*,
    tracks::{self, Tracks, rate},
};
use std::{collections::BTreeMap, path::Path};
pub(crate) fn points(x: &J) -> R<Option<(f64, f64, f64)>> {
    if *x == J::Null {
        return Ok(None);
    }
    let p = x.items()?;
    if !(2..=3).contains(&p.len()) {
        return fail("2D landmark needs [u,v,confidence?]");
    }
    let c = p.get(2).map(J::f).transpose()?.unwrap_or(1.);
    Ok((c > 0.).then_some((p[0].f()?, p[1].f()?, c)))
}
pub fn view_sources(j: &J) -> R<J> {
    named_views(j, "views")
}
pub(crate) fn named_views(j: &J, key: &str) -> R<J> {
    let mut rows = crate::input_doc(j, key)?;
    if let Ok(manifest) = j[key].s() {
        let dir = Path::new(manifest)
            .parent()
            .ok_or("views file has no parent")?;
        if let J::Obj(map) = &mut rows {
            for value in map.values_mut() {
                if let Ok(p) = value.s() {
                    *value = st(&dir.join(p).to_string_lossy());
                }
            }
        }
    }
    Ok(rows)
}
fn views(j: &J) -> R<BTreeMap<String, J>> {
    let rows = view_sources(j)?;
    let map = rows.obj()?;
    if map.len() < 2 {
        return fail("two or more synchronized views required");
    }
    map.iter()
        .map(|(k, v)| {
            Ok((
                k.clone(),
                if let Ok(p) = v.s() {
                    crate::landmarks::read(Path::new(p), j)?
                } else {
                    v.clone()
                },
            ))
        })
        .collect()
}
pub fn sync(j: &J) -> R<J> {
    let data = views(j)?;
    let tol = j["tolerance_f"].opt_u(2)?;
    let mut overall = "pass";
    let mut report = vec![];
    if j["events"].items()?.is_empty() {
        return fail("specify at least one sync event");
    }
    for (ei, e) in j["events"].items()?.iter().enumerate() {
        let mut found = obj([]);
        let mut evidence = obj([]);
        let mut times = vec![];
        for (name, ds) in &data {
            let key = e["joint"].s()?;
            let rows = ds["joints"][key].items()?;
            let range = if e["range"] == J::Null {
                [0., rows.len().saturating_sub(1) as f64]
            } else {
                e["range"].numbers()?
            };
            if range[0] < 0.
                || range[1] < range[0]
                || range[0].fract() != 0.
                || range[1].fract() != 0.
                || range[1] >= rows.len() as f64
            {
                return fail("sync event range outside source frames");
            }
            let mut best = None;
            let mut previous = None;
            let mut top = f64::NEG_INFINITY;
            let mut track = vec![];
            for (i, r) in rows.iter().enumerate() {
                if (i as f64) < range[0] || (i as f64) > range[1] {
                    continue;
                }
                if let Some((x, y, _)) = points(r)? {
                    track.push((i, x, y))
                }
            }
            let auto_contact = e["range"] == J::Null && e["kind"].s()? == "contact";
            let mut height = 0.;
            if auto_contact {
                let mut extent = Vec::new();
                for (i, _, _) in &track {
                    let mut ys = vec![];
                    for line in ds["joints"].obj()?.values() {
                        if let Some(p) = line.items()?.get(*i)
                            && let Some((_, y, _)) = points(p)?
                        {
                            ys.push(y);
                        }
                    }
                    if ys.len() >= 3 {
                        ys.sort_by(f64::total_cmp);
                        extent.push(ys[ys.len() - 1] - ys[0]);
                    }
                }
                height = crate::timeline::median(extent).unwrap_or(0.);
                let joints = ds["joints"].obj()?;
                if let Some(head) = joints.get("nose").filter(|_| {
                    !joints
                        .keys()
                        .any(|k| k.ends_with("_paw") || k == "back_left_thai")
                }) {
                    let head = head.items()?;
                    track.retain(|(i, _, y)| {
                        head.get(*i)
                            .and_then(|r| points(r).ok().flatten())
                            .is_some_and(|(_, h, _)| y - h > height * 0.35)
                    });
                }
            }
            let mut ys: Vec<_> = track.iter().map(|a| a.2).collect();
            ys.sort_by(f64::total_cmp);
            let ground = if ys.is_empty() {
                f64::NAN
            } else if auto_contact {
                ys[(ys.len() - 1) * 9 / 10]
            } else {
                ys[ys.len() - 1]
            };
            let floor_frame = track.iter().find(|p| p.2 == ground).map(|p| p.0);
            let mut why = obj([
                ("searched", nums(range)),
                ("valid_frames", num(track.len())),
            ]);
            if e["kind"].s()? == "contact" {
                why["ground_reference_frame"] = floor_frame.map_or(J::Null, num);
                why["ground_y_px"] = if ground.is_finite() {
                    J::Num(ground)
                } else {
                    J::Null
                }
            }
            let mut airborne = 0;
            let mut armed = false;
            let mut settled = 0;
            // unset, the settle band scales with the subject's pixel height; a given height_px is used as
            // is, except that a band <= 0 (it can match no frame) takes 1.2 % of it as the baseline did
            let near = match e["height_px"].opt_f(f64::max(3., height * 0.012))? {
                h if h <= 0. && auto_contact => {
                    let used = h.max(height * 0.012);
                    crate::system::adjusted(
                        &format!("events.{ei}.height_px"),
                        J::Num(h),
                        J::Num(used),
                        "nonpositive_band",
                    );
                    used
                }
                h => h,
            };
            if auto_contact {
                why["height_px_used"] = J::Num(near);
            }
            for (i, x, y) in track {
                match e["kind"].s()? {
                    "apex" => {
                        if -y > top {
                            top = -y;
                            best = Some(i)
                        }
                    }
                    "contact" => {
                        if auto_contact {
                            let speed = e["speed_px_frame"].opt_f(3.)?;
                            if previous.is_none_or(|(k, _, _)| i != k + 1) {
                                airborne = 0;
                                armed = false;
                                settled = 0;
                            }
                            if ground - y > (3. * near).max(height * 0.06) {
                                airborne += 1;
                                armed |= airborne >= 2;
                            } else {
                                airborne = 0;
                            }
                            if armed
                                && (ground - y).abs() <= near
                                && previous
                                    .is_some_and(|(_, px, py)| f64::hypot(x - px, y - py) <= speed)
                            {
                                settled += 1;
                                if settled >= 2 {
                                    best = Some(i - 1);
                                    why["settled_through"] = num(i);
                                    break;
                                }
                            } else {
                                settled = 0;
                            }
                            previous = Some((i, x, y));
                            continue;
                        }
                        if let Some((k, px, py)) = previous
                            && i == k + 1
                            && ground - y <= e["height_px"].opt_f(3.)?
                            && f64::hypot(x - px, y - py) <= e["speed_px_frame"].opt_f(3.)?
                        {
                            best = Some(i);
                            why["previous_frame"] = num(k);
                            why["speed_px_frame"] = J::Num(f64::hypot(x - px, y - py));
                            why["ground_gap_px"] = J::Num(ground - y);
                            break;
                        }
                        previous = Some((i, x, y))
                    }
                    _ => return fail("sync kind must be apex or contact"),
                }
            }
            why["selected_frame"] = best.map_or(J::Null, num);
            if best.is_none() {
                why["reason"] = st(if auto_contact {
                    "no observable airborne-to-planted transition in contiguous reliable observations"
                } else {
                    "no valid observation satisfying the event criteria in the searched range"
                })
            }
            evidence[name.as_str()] = why;
            if let Some(f) = best {
                times.push(f);
                found[name.as_str()] = num(f)
            } else {
                found[name.as_str()] = J::Null
            }
        }
        let spread = times
            .iter()
            .max()
            .zip(times.iter().min())
            .map(|(a, b)| a - b);
        let ok = times.len() == data.len() && spread.is_some_and(|v| v <= tol);
        let status = if ok {
            "pass"
        } else if times.len() != data.len() {
            "inconclusive"
        } else {
            "fail"
        };
        if status == "fail" || (overall == "pass" && status == "inconclusive") {
            overall = status;
        }
        report.push(obj([
            ("joint", e["joint"].clone()),
            ("frames", found),
            ("diagnostics", evidence),
            ("spread_f", spread.map_or(J::Null, num)),
            ("status", st(status)),
        ]))
    }
    Ok(obj([("status", st(overall)), ("events", arr(report))]))
}
pub(crate) fn panel<'a>(cams: &'a J, name: &str) -> R<&'a J> {
    cams["panels"]
        .items()?
        .iter()
        .find(|c| c["name"].s().ok() == Some(name))
        .ok_or_else(|| {
            let names = cams["panels"].list().unwrap_or(&[]).iter();
            format!(
                "unknown camera panel {name}{}",
                crate::discovery::name_help(name, names.filter_map(|c| c["name"].s().ok()))
            )
            .into()
        })
}
pub(crate) fn projection(c: &J, h: f64) -> R<[[f64; 4]; 3]> {
    if c["P_pixel"] != J::Null {
        let p = c["P_pixel"].items()?;
        if p.len() != 3 {
            return fail("P_pixel must be 3x4");
        }
        return Ok([p[0].numbers()?, p[1].numbers()?, p[2].numbers()?]);
    }
    if c["K_ortho"] != J::Null && c["world_to_camera"] != J::Null {
        let k = c["K_ortho"].items()?;
        let e = c["world_to_camera"].items()?;
        if k.len() != 3 || e.len() != 4 {
            return fail("camera needs 3x4 K_ortho and 4x4 world_to_camera");
        }
        let rows = e.iter().map(J::numbers::<4>).collect::<R<Vec<_>>>()?;
        let mut p = [[0.; 4]; 3];
        for (row, out) in k.iter().zip(&mut p) {
            let v = row.numbers::<4>()?;
            for i in 0..4 {
                out[i] = (0..4).map(|j| v[j] * rows[j][i]).sum()
            }
        }
        return Ok(p);
    }
    let cv = |name: &str| -> R<V> {
        let [x, y, z] = c[name].numbers()?;
        Ok(V(x, z, -y))
    };
    let r = cv("right")? * c["px_per_m"].f()?;
    let u = cv("up")? * (-c["px_per_m"].f()?);
    let center = cv("centre")?;
    Ok([
        [r.0, r.1, r.2, c["w"].f()? / 2. - r.dot(center)],
        [u.0, u.1, u.2, h / 2. - u.dot(center)],
        [0., 0., 0., 1.],
    ])
}
pub fn clean(j: &J) -> R<J> {
    let mut d = crate::input_doc(j, "tracks")?;
    let fps = rate(&d["fps"], 30.)?;
    let units = j["meters_per_unit"].opt_f(d["meters_per_unit"].opt_f(1.)?)?;
    if units <= 0. {
        return fail("meters_per_unit must be positive");
    }
    d["meters_per_unit"] = J::Num(units);
    let plant = match j["mode"].s().unwrap_or("detect") {
        "plant_all" => true,
        "detect" => false,
        _ => return fail("contact mode must be detect or plant_all"),
    };
    let mut tracks: Tracks = BTreeMap::new();
    let mut n = None;
    for (k, v) in d["joints"].obj()? {
        let mut p = v
            .items()?
            .iter()
            .map(|x| {
                if *x == J::Null {
                    Ok(V(f64::NAN, 0., 0.))
                } else {
                    Ok(V::from(x.numbers::<3>()?))
                }
            })
            .collect::<R<Vec<_>>>()?;
        if p.is_empty() || n.is_some_and(|i| i != p.len()) {
            return fail("inconsistent track lengths");
        }
        if p.iter().all(|v| !v.len().is_finite()) {
            continue;
        }
        tracks::fill(&mut p)?;
        n = Some(p.len());
        tracks.insert(k.clone(), p);
    }
    let n = n.ok_or("no joint tracks")?;
    if j["op"].s()? == "mirror-fix" {
        let auto = arr(tracks.keys().filter_map(|k| {
            let other = if let Some(base) = k.strip_suffix(".L") {
                format!("{base}.R")
            } else if k.contains("left") {
                k.replace("left", "right")
            } else {
                return None;
            };
            tracks
                .contains_key(&other)
                .then(|| arr([arr([st(k), st(&other)])]))
        }));
        let changes = tracks::fix_swaps(
            &mut tracks,
            if j["groups"] == J::Null {
                &auto
            } else {
                &j["groups"]
            },
            n,
        )?;
        d["corrected_frames"] = arr(changes.into_iter().map(num));
    } else {
        let mut contacts = obj([]);
        let mut spans = obj([]);
        let mut grounds = obj([]);
        let axis = j["up_axis"].opt_u(if d["space"].s().ok() == Some("gltf_y_up") {
            1
        } else {
            2
        })?;
        if axis > 2 {
            return fail("up_axis must be 0,1,2");
        }
        let relative =
            d["unit_basis"].s().ok() == Some("relative_stature") && j["meters_per_unit"] == J::Null;
        let stature = crate::observation::extent(&tracks, axis).unwrap_or(1.);
        let height = j["height"].opt_f(if relative {
            stature * units * 0.022
        } else {
            0.035
        })?;
        let speed = j["speed"].opt_f(if relative {
            stature * units * 0.38
        } else {
            0.6
        })?;
        let mut defaults = obj([]);
        if j["points"] == J::Null {
            for k in tracks
                .keys()
                .filter(|k| k.starts_with("ankle.") || k.ends_with("_paw"))
            {
                defaults[k.strip_prefix("ankle.").unwrap_or(k)] = st(k);
            }
            if defaults.obj()?.is_empty() {
                return fail("no recognizable feet; provide points for contact detection");
            }
        }
        let points = if j["points"] == J::Null {
            &defaults
        } else {
            &j["points"]
        };
        let ground = (j["ground"] != J::Null)
            .then(|| j["ground"].f())
            .transpose()?;
        for (k, v) in points.obj()? {
            let line = tracks.get(v.s()?).ok_or("missing contact keypoint")?;
            let heights: Vec<f64> = line.iter().map(|p| p.a()[axis]).collect();
            let steps: Vec<f64> = (0..n)
                .map(|i| (line[i] - line[i.saturating_sub(1)]).len())
                .collect();
            let (floor, on) = contact_rule(&heights, &steps, fps, ground, height, speed, units);
            let mut active = None;
            let mut intervals = vec![];
            let mut flags = vec![];
            for (i, on) in on.into_iter().enumerate() {
                let on = plant || on;
                flags.push(J::Bool(on));
                if on {
                    active.get_or_insert(i);
                } else if let Some(start) = active.take() {
                    intervals.push(arr([num(start), num(i - 1)]))
                }
            }
            if let Some(start) = active {
                intervals.push(arr([num(start), num(n - 1)]))
            }
            spans[k.as_str()] = arr(intervals);
            contacts[k.as_str()] = arr(flags);
            grounds[k.as_str()] = J::Num(floor)
        }
        d["contacts"] = contacts;
        d["contact_spans"] = spans;
        // ground per point: the request's `ground`, else the 5th percentile of that point's up coordinate
        d["contact_ground"] = grounds;
        d["contact_ground_rule"] = st(if j["ground"] == J::Null {
            "point_height_p5"
        } else {
            "request.ground"
        })
    }
    for (k, v) in tracks {
        d["joints"][k.as_str()] = arr(v.into_iter().map(|v| nums(v.a())))
    }
    Ok(d)
}
/// Contact rule of contact-detect and sample, per point: in contact where the point lies within
/// `height` of the floor and moves at most `speed` (heights and per-frame steps times `units` are
/// metres); floor = `ground`, else the 5th percentile of `heights`. Returns (floor, flags).
fn contact_rule(
    heights: &[f64],
    steps: &[f64],
    fps: f64,
    ground: Option<f64>,
    height: f64,
    speed: f64,
    units: f64,
) -> (f64, Vec<bool>) {
    let floor = ground.unwrap_or_else(|| {
        let mut ys = heights.to_vec();
        ys.sort_by(f64::total_cmp);
        ys[(ys.len() - 1) / 20]
    });
    let flags = heights
        .iter()
        .zip(steps)
        .map(|(&h, &s)| (h - floor) * units <= height && s * fps * units <= speed)
        .collect();
    (floor, flags)
}

/// `contact_rule` on heights and steps in metres (`steps_m[i]`: metres moved over the frame
/// interval ending at sample i).
pub(crate) fn contact_spans(
    heights: &[f64],
    steps_m: &[f64],
    fps: f64,
    ground: Option<f64>,
    height: f64,
    speed: f64,
) -> (f64, Vec<bool>) {
    contact_rule(heights, steps_m, fps, ground, height, speed, 1.)
}

pub fn timing(j: &J) -> R<J> {
    let d = crate::input_doc(j, "timing")?;
    let fps = rate(&j["fps"], 30.)?;
    let tell = d["tell_s"].f()?;
    let hit = d["hit_s"].f()?;
    let recovery = d["recovery_s"].f()?;
    if tell < 0. || hit < tell || recovery <= 0. {
        return fail("need 0 <= tell_s <= hit_s and positive recovery_s");
    }
    let a = j["source_tell"].u()?;
    let b = j["source_hit"].u()?;
    let c = j["source_end"].u()?;
    let t = (tell * fps).round() as usize;
    let h = (hit * fps).round() as usize;
    let end = h + (recovery * fps).round() as usize;
    let mut keys = if t == 0 {
        Vec::new()
    } else {
        vec![[j["source_start"].opt_u(0)?, 0]]
    };
    // tell_s == hit_s means the tell ends on the hit: anchor the hit only.
    let anchors = if t == h {
        vec![[b, h], [c, end]]
    } else {
        vec![[a, t], [b, h], [c, end]]
    };
    for pair in anchors {
        if keys.last() == Some(&pair) {
            continue;
        }
        if keys
            .last()
            .is_some_and(|p| p[0] >= pair[0] || p[1] >= pair[1])
        {
            return fail(
                "game timing anchors collapse or reverse; check frame rate and source events",
            );
        }
        keys.push(pair)
    }
    Ok(obj([
        ("retime", arr(keys.iter().map(|p| arr(p.map(num))))),
        ("hit_frame", num(h)),
        ("tell_end_frame", num(t)),
        ("frames", num(end + 1)),
        ("game_duration_s", J::Num(hit + recovery)),
    ]))
}
pub fn check_root(j: &J) -> R<()> {
    if matches!(j["mode"].s()?, "in_place" | "keep") {
        j["output"]
            .s()
            .map_err(|e| format!("root-motion.output: {e}"))?;
    }
    Ok(())
}

pub fn root(m: &Model, j: &J) -> R<J> {
    let clip = m.clip(j["source_clip"].s()?)?;
    let source_fps = clip.source_fps();
    let fps = rate(&j["fps"], source_fps.unwrap_or(30.))?;
    let id = m.id(j["bone"].s()?)?;
    let correction_node = clip.translation_node(m, id);
    let base = m.world(&clip.pose(m, 0.))[id].1;
    let count = (clip.duration * fps).round() as usize + 1;
    // per frame: the sampled pose and its export copy, plus one world_displacement row
    crate::dynamics::check_track_size(
        "root-motion frames",
        count as f64,
        m.names.len() * 2 * std::mem::size_of::<Tr>() + 256,
        "lower fps",
    )?;
    let mode = j["mode"].s()?;
    if !["in_place", "extract", "keep"].contains(&mode) {
        return fail("root mode must be in_place, extract or keep");
    }
    let axes = j["axes"].numbers::<3>().unwrap_or([1., 0., 1.]);
    let source_name = j["source_clip"].s()?;
    let default_clip = if source_name == "@rest" || source_name.starts_with('#') {
        "root_motion"
    } else {
        source_name
    };
    let output_clip = j["clip"].s().unwrap_or(default_clip);
    let mut trajectory = vec![];
    let mut poses = vec![];
    let mut remaining = V(0., 0., 0.);
    for i in 0..count {
        let mut pose = clip.pose(m, i as f64 / fps);
        let w = m.world(&pose);
        let d = w[id].1 - base;
        let d = V(d.0 * axes[0], d.1 * axes[1], d.2 * axes[2]);
        trajectory.push(nums(d.a()));
        if mode != "extract" {
            if mode == "in_place" {
                pose[correction_node].t = pose[correction_node].t
                    - m.parent[correction_node].map_or(d, |p| w[p].inv_dir(d))
            }
            remaining = m.world(&pose)[id].1 - base;
            poses.push(pose)
        } else {
            remaining = w[id].1 - base;
        }
        crate::tick()?
    }
    if mode != "extract" {
        export(
            m,
            output_clip,
            fps,
            &poses,
            false,
            Path::new(j["output"].s()?),
            j["keep_static_bones"] == J::Bool(true),
        )?
    }
    Ok(obj([
        ("frames", num(count)),
        ("fps", J::Num(fps)),
        ("source_fps", source_fps.map_or(J::Null, J::Num)),
        ("output_fps", J::Num(fps)),
        (
            "clip",
            if mode == "extract" {
                J::Null
            } else {
                st(output_clip)
            },
        ),
        ("source_fps_inferred", J::Bool(clip.fps_is_inferred())),
        (
            "correction_node",
            if mode == "in_place" {
                st(&m.names[correction_node])
            } else {
                J::Null
            },
        ),
        (
            "removed_m",
            if mode == "in_place" {
                trajectory.last().cloned().unwrap_or(J::Null)
            } else {
                nums([0., 0., 0.])
            },
        ),
        ("remaining_m", nums(remaining.a())),
        ("world_displacement", arr(trajectory)),
    ]))
}
