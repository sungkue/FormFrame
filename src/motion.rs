use crate::buffers::read_file;
use crate::{R, fail, json::*, math::*, model::*};
use crate::{
    kinematics::{ReachMiss, ik, pole_local, turn},
    tracks::*,
};
use std::path::Path;
struct Link {
    bone: usize,
    tip: usize,
    from: String,
    to: String,
    cal: Q,
    weight: f64,
    side: Option<(String, String, V)>,
}
struct Foot {
    ids: [usize; 3],
    key: String,
    contact: Vec<bool>,
    source_span: Vec<usize>,
    last_source: Option<usize>,
    goal: Option<V>,
    pole: V,
    local_pole: bool,
}
fn distribute_twist(m: &Model, poses: &mut [Vec<Tr>], spec: &J) -> R<()> {
    let mut links = vec![];
    if *spec == J::Bool(true) {
        for (i, name) in m.names.iter().enumerate() {
            let name = name.to_lowercase();
            if !["roll", "twist"].iter().any(|s| name.contains(s)) {
                continue;
            }
            let stem = name.replace("twist", "").replace("roll", "");
            let clean = |s: &str| {
                s.chars()
                    .filter(|c| c.is_alphabetic())
                    .collect::<String>()
                    .to_lowercase()
            };
            let sibling = m
                .names
                .iter()
                .enumerate()
                .find(|(k, n)| *k != i && m.parent[*k] == m.parent[i] && clean(n) == clean(&stem))
                .map(|(k, _)| k);
            if let Some(source) = sibling.or(m.parent[i]) {
                links.push((source, i, 0.5));
            }
        }
    } else if *spec != J::Bool(false) {
        for e in spec.list()? {
            links.push((
                m.id(e["source"].s()?)?,
                m.id(e["twist"].s()?)?,
                e["ratio"].opt_f(0.5)?,
            ))
        }
    }
    for (src, tw, r) in links {
        let child = m.parent[tw] == Some(src);
        if src == tw || (!child && m.parent[tw] != m.parent[src]) || !(0.0..=1.0).contains(&r) {
            return fail("twist bones must be a parent/child or sibling pair with ratio 0..1");
        }
        let axis = if child && m.rest[tw].t.len() > 1e-9 {
            m.rest[tw].t
        } else {
            m.order
                .iter()
                .find(|&&i| m.parent[i] == Some(src) && m.rest[i].t.len() > 1e-9)
                .map_or(m.rest[src].q.inv().rot(m.rest[src].t), |&i| m.rest[i].t)
        }
        .unit();
        if axis.len() < 0.5 {
            return fail("cannot infer twist axis");
        }
        for pose in poses.iter_mut() {
            let orig = pose[src].q;
            let local = m.rest[src].q.inv() * orig;
            let roll = Q(axis * axis.dot(local.0), local.1).unit();
            let part = Q::default().slerp(roll, r);
            pose[src].q = orig * part.inv();
            for &i in &m.order {
                if m.parent[i] == Some(src) {
                    pose[i].q = part * pose[i].q;
                    pose[i].t = part.rot(pose[i].t)
                }
            }
            if !child {
                let delta = orig * part * orig.inv();
                pose[tw].q = delta * pose[tw].q;
                let correction = pose[tw].q.inv() * delta.inv() * pose[tw].q;
                for &i in &m.order {
                    if m.parent[i] == Some(tw) {
                        pose[i].q = correction * pose[i].q;
                        pose[i].t = correction.rot(pose[i].t)
                    }
                }
            }
        }
    }
    Ok(())
}
pub fn retarget(m: &Model, j: &J) -> R<J> {
    let MotionSource {
        automatic,
        cfg,
        mut tracks,
        meta,
        n,
        fps,
        srcfps,
        rig_info,
    } = load_motion(m, j)?;
    let TimeMapping {
        edit,
        mut event,
        tell,
        kept,
        mut times,
    } = map_time(j, &meta, &tracks, n, srcfps, fps)?;
    let units = meta["meters_per_unit"].opt_f(1.)?;
    if units <= 0. {
        return fail("meters_per_unit must be positive");
    }
    // the output poses and their export copy
    crate::dynamics::check_track_size(
        "retarget output poses (frames x bones)",
        times.len() as f64 * m.names.len() as f64,
        2 * std::mem::size_of::<Tr>(),
        "shorten the output (source_range, cut, retime or fps)",
    )?;
    let Calibration {
        fixed,
        swapped,
        cal,
        mode,
        use_stored,
        cf,
        base,
        w,
        pair_ratios,
        speed,
    } = calibrate(
        m,
        j,
        &meta,
        &cfg,
        &rig_info,
        &mut tracks,
        &kept,
        n,
        automatic,
        srcfps,
    )?;
    let links = calibrated_links(m, &cfg, &cal, &w, mode)?;
    let mut feet = contact_feet(m, &cfg, &meta, &tracks, &kept, n, units, srcfps, speed)?;
    let root = &cfg["root"];
    let mut scale = root["scale"].opt_f(1.)?;
    if root["scale_pairs"] != J::Null {
        scale = crate::timeline::median(pair_ratios).ok_or("no usable scale pairs")?
    } else if root["scale_bones"] != J::Null {
        let a = root["scale_bones"].items()?;
        let b = root["scale_joints"].items()?;
        if a.len() != 2 || b.len() != 2 {
            return fail("scale pairs need two entries");
        }
        let v = (track(&cal, b[0].s()?, 0.)? - track(&cal, b[1].s()?, 0.)?).len();
        if v < 1e-8 {
            return fail("zero scale reference");
        }
        scale = (w[m.id(a[0].s()?)?].1 - w[m.id(a[1].s()?)?].1).len() / v
    }
    let root_id = if *root != J::Null {
        Some(m.id(root["bone"].s()?)?)
    } else {
        None
    };
    let mut chains = vec![];
    for chain in cfg["chains"].list()? {
        let strength = chain["strength"].opt_f(0.25)?;
        if !(0.0..=1.).contains(&strength) {
            return fail("chain strength outside 0..1");
        }
        for name in chain["bones"].items()? {
            chains.push((m.id(name.s()?)?, strength))
        }
    }
    let bind = m.world(&m.rest);
    let bones: std::collections::BTreeSet<_> = m
        .meshes
        .iter()
        .flat_map(|p| p.binds.iter().map(|v| v.0))
        .collect();
    let lengths: Vec<_> = (0..m.rest.len())
        .map(|i| {
            m.parent[i]
                .filter(|p| {
                    bones.contains(&i) && bones.contains(p) && (automatic || Some(i) != root_id)
                })
                .map(|p| (bind[i].1 - bind[p].1).len())
        })
        .collect();
    let preserve = |pose: &mut [Tr]| {
        let mut ws = vec![Tr::default().mat(); pose.len()];
        for &i in &m.order {
            if let Some(a) = m.parent[i] {
                if let Some(len) = lengths[i] {
                    let now = ws[a].dir(pose[i].t).len();
                    if now > 1e-8 && len > 1e-8 {
                        pose[i].t = pose[i].t * (len / now)
                    }
                }
                ws[i] = ws[a].mul(pose[i].mat())
            } else {
                ws[i] = pose[i].mat()
            }
        }
    };
    let mut poses = forward_poses(
        m, &base, &w, &tracks, &times, root, scale, automatic, &links, &chains,
    )?;
    let sigma = j["rotation_sigma"].opt_f(if automatic {
        (fps / 30.)
            * (kept.len() as f64 / times.len() as f64)
                .sqrt()
                .clamp(1., 2.5)
    } else {
        0.
    })?;
    if j["rotation_sigma"] == J::Null && sigma > 0. {
        crate::system::adjusted(
            "rotation_sigma",
            J::Null,
            J::Num(sigma),
            "auto_mapping_smoothing",
        );
    }
    crate::timeline::smooth_rotations(
        &mut poses,
        sigma,
        edit["hit_frame"].u().ok(),
        j["hit_protect"].opt_u(if automatic { 0 } else { 1 })?,
    )?;
    let duration = (poses.len() - 1) as f64 / fps;
    let into = j["idle_in_s"].opt_f(0.)?;
    let from = j["idle_from_s"].opt_f(duration)?;
    if into < 0. || from < into || from > duration + 1e-8 {
        return fail("idle transitions must be ordered within output duration");
    }
    let mut markers: Vec<_> = times.iter().map(|t| t.round() as usize).collect();
    let anchor = blend_idle(
        m, &mut poses, &base, &w, &feet, &markers, root_id, fps, duration, into, from, automatic,
        preserve,
    );
    let qa_cfg = crate::input_doc(j, "config")?;
    let (floor, floor_rule) = if qa_cfg["floor_y"] == J::Null {
        (lowest(m, &w), "calibration_pose_mesh_min_y")
    } else {
        (qa_cfg["floor_y"].f()?, "config.floor_y")
    };
    let mut qa = obj([("fps", J::Num(fps)), ("floor_y", J::Num(floor))]);
    let mut tell_held = None;
    if let Some(count) = tell {
        qa["tell_frames"] = num(count);
        // The game owns the anticipation interval. Keep its authored preparation pose until the strike begins.
        if count > 0 && count < poses.len() && j["hold_tell_pose"] != J::Bool(false) {
            let ready = poses[count].clone();
            let source = times[count];
            for frame in 0..count {
                poses[frame].clone_from(&ready);
                times[frame] = source;
            }
            let held = arr([num(0), num(count - 1)]);
            if j["hold_tell_pose"] == J::Null {
                crate::system::adjusted("hold_tell_pose", J::Null, held.clone(), "tell_pose_held");
            }
            tell_held = Some(held);
        }
    }
    if event != J::Null {
        let joint = event["joint"].s()?;
        let role = cfg["bones"]
            .items()?
            .iter()
            .find_map(|b| (b["from"].s().ok() == Some(joint)).then_some(&b["bone"]))
            .or_else(|| {
                cfg["bones"]
                    .items()
                    .ok()?
                    .iter()
                    .find_map(|b| (b["to"].s().ok() == Some(joint)).then_some(&b["tip"]))
            });
        if let Some(role) = role {
            let bone = m.id(role.s()?)?;
            let goal = edit["hit_frame"].u()?;
            qa["event_marker"] = role.clone();
            qa["hit_frame"] = num(goal);
            qa["game_duration_s"] = J::Num(duration);
            let adjusted = crate::timeline::align_peak(m, &mut poses, &mut times, bone, goal)?;
            event["output_observed_peak"] = num(adjusted);
            event["output_target"] = num(goal);
            event["model_marker"] = role.clone();
        }
    }

    markers = times.iter().map(|t| t.round() as usize).collect();
    let (goals, span) = contact_goals(
        m,
        &poses,
        &markers,
        &mut feet,
        &w,
        into > 0.,
        from < duration,
    );
    qa["feet"] = arr(feet.iter().enumerate().map(|(k, ft)| {
        obj([
            ("bone", st(&format!("#{}", ft.ids[2]))),
            (
                "contacts",
                arr(goals.iter().map(|g| J::Bool(g[k].is_some()))),
            ),
            ("contact_ids", arr(span.iter().map(|s| num(s[k])))),
        ])
    }));
    let mut warnings = vec![];
    let (max_lift, residual, contact_frames, feet_miss, ik_report) = solve_constraints(
        m,
        j,
        &qa_cfg,
        &chains,
        &mut poses,
        &feet,
        &goals,
        root_id,
        automatic,
        fps,
        &w,
        floor,
        &mut warnings,
    )?;
    let cubic = match j["interpolation"].s().unwrap_or("linear") {
        "linear" => false,
        "bezier" => true,
        _ => return fail("interpolation must be linear or bezier"),
    };
    let events = clip_events(&edit, &feet, &goals, &span, tell, fps, duration);
    distribute_twist(m, &mut poses, &j["twist_bones"])?;
    export_animation(
        m,
        j["clip"].s()?,
        fps,
        &poses,
        cubic,
        Path::new(j["output"].s()?),
        AnimationOptions {
            keep_static_bones: j["keep_static_bones"] == J::Bool(true),
            qa: Some(&qa),
            events: Some(&events),
            source: m.animation(j["clip"].s()?).ok(),
            ..Default::default()
        },
    )?;
    // A segment played far slower than the source is a few frames held on screen, not motion.
    for p in edit["retime"].list()?.windows(2) {
        let (a, b) = (p[0].items()?, p[1].items()?);
        let (src, out) = (b[0].f()? - a[0].f()?, b[1].f()? - a[1].f()?);
        let stretch = (out / fps) / (src / srcfps);
        if stretch > 4. {
            warnings.push(st(&format!(
                "source frames {}..{} play {stretch:.1}x slower than recorded; the source likely ends early (see source_range) — trim the timing or use a longer reliable take",
                a[0].f()?, b[0].f()?
            )));
        }
    }
    let mut result = obj([
        ("warnings", arr(warnings)),
        ("frames", num(times.len())),
        ("fps", J::Num(fps)),
        ("rig", rig_info),
        ("root_scale", J::Num(scale)),
        ("source_event", event),
        (
            "source_range",
            arr([num(kept[0]), num(*kept.last().unwrap())]),
        ),
        ("hit_frame", edit["hit_frame"].clone()),
        ("calibration", st(if use_stored { "track" } else { mode })),
        (
            "calib_frames",
            if use_stored {
                meta["calib_frame"].clone()
            } else {
                arr(cf.into_iter().map(num))
            },
        ),
        (
            "source_frames",
            arr(times.iter().map(|&t| {
                let a = t.floor() as usize;
                let b = (a + 1).min(kept.len() - 1);
                if kept[b] - kept[a] > 1 {
                    num(kept[t.round() as usize])
                } else {
                    J::Num(kept[a] as f64 + (kept[b] - kept[a]) as f64 * t.fract())
                }
            })),
        ),
        (
            "source_contact_frames",
            arr(markers.iter().map(|&i| num(kept[i]))),
        ),
        (
            "idle_anchor_foot",
            anchor.map_or(J::Null, |(_, _, i)| st(&feet[i].key)),
        ),
        ("repaired_points", num(fixed)),
        ("swapped_groups", num(swapped)),
        ("contact_samples", num(contact_frames)),
        ("max_floor_lift_model_units", J::Num(max_lift)),
        ("max_contact_error_model_units", J::Num(residual)),
        ("contacts_reached", J::Bool(feet_miss.frames.is_empty())),
        ("rotation_sigma", J::Num(sigma)),
        ("floor_y", J::Num(floor)),
        ("floor_rule", st(floor_rule)),
    ]);
    if let Some(held) = tell_held {
        result["tell_held_frames"] = held;
    }
    if let Some(frames) = feet_miss.ranges() {
        result["max_contact_deficit_model_units"] = J::Num(feet_miss.max);
        result["unreachable_contact_frames"] = st(&frames);
    }
    if !ik_report.is_empty() {
        result["ik_report"] = arr(ik_report);
    }
    if events != J::Null {
        result["events"] = events;
    }
    Ok(result)
}

struct MotionSource {
    automatic: bool,
    cfg: J,
    tracks: Tracks,
    meta: J,
    n: usize,
    fps: f64,
    srcfps: f64,
    rig_info: J,
}
/// JSON tracks: the documented `{"joints":{..}}` layout, or legacy per-frame rows `[{name:[x,y,z]}, ...]`.
fn json_tracks(meta: &J) -> R<Tracks> {
    if let J::Arr(frames) = meta {
        let mut t = Tracks::new();
        let first = frames.first().ok_or("empty tracks")?.obj()?;
        for name in first.keys() {
            t.insert(
                name.clone(),
                frames
                    .iter()
                    .map(|fr| point(&fr[name.as_str()]))
                    .collect::<R<_>>()?,
            );
        }
        return Ok(t);
    }
    crate::tracks::check(meta, 3..=3)?;
    meta["joints"]
        .obj()?
        .iter()
        .map(|(k, v)| Ok((k.clone(), v.items()?.iter().map(point).collect::<R<_>>()?)))
        .collect()
}
fn load_motion(m: &Model, j: &J) -> R<MotionSource> {
    let automatic = j["mapping"] == J::Null;
    let mut cfg = if automatic {
        obj([])
    } else {
        crate::input_doc(j, "mapping")?
    };
    let path = Path::new(j["tracks"].s()?);
    let bytes = read_file(path, crate::system::mem_budget_bytes() as u64)?;
    let mut meta = J::Null;
    let tracks = if bytes.starts_with(b"\x93NUMPY") {
        // f32 coordinates expand to f64 while the source buffer is still live.
        Model::check_load_budget(path, bytes.len() as u64 * 3, 0)?;
        npy(
            &bytes,
            if automatic {
                j["joint_names"]
                    .items()
                    .map_err(|_| "unlabelled NPY needs joint_names (or a mapping)")?
            } else {
                cfg["joint_names"].items()?
            },
        )?
    } else {
        let named = |e: Box<dyn std::error::Error + Send + Sync>| {
            format!("tracks: {}: {e}", path.display())
        };
        Model::check_load_budget(path, bytes.len() as u64, bytes.len() as u64)?;
        meta = parse(&bytes).map_err(named)?;
        json_tracks(&meta).map_err(named)?
    };
    drop(bytes);
    let n = tracks.values().next().ok_or("no joints")?.len();
    if n == 0 || tracks.values().any(|v| v.len() != n) || meta["frames"].opt_u(n)? != n {
        return fail("inconsistent frame count");
    }
    let srcfps = rate(&meta["fps"], j["source_fps"].opt_f(30.)?)?;
    let fps = rate(&j["fps"], srcfps)?;
    let mut rig_info = J::Null;
    if automatic {
        (cfg, rig_info) = crate::rig::infer(
            m,
            &tracks,
            if j["source_space"] == J::Null {
                &meta["space"]
            } else {
                &j["source_space"]
            },
        )?;
    }
    // Per-bone follow strength on top of the auto or file mapping, e.g. a sword arm that should stay still.
    if let J::Obj(over) = &j["bone_weights"] {
        let mut hit = vec![false; over.len()];
        if let J::Arr(bones) = &mut cfg["bones"] {
            for b in bones.iter_mut() {
                let id = m.id(b["bone"].s()?)?;
                for (k, (name, w)) in over.iter().enumerate() {
                    if m.id(name)? == id {
                        let w = w.f()?;
                        if !(0.0..=1.).contains(&w) {
                            return fail("bone_weights values must be within 0..1");
                        }
                        b["weight"] = J::Num(w);
                        hit[k] = true;
                    }
                }
            }
        }
        if let Some(((name, _), _)) = over.iter().zip(&hit).find(|(_, h)| !**h) {
            return fail(&format!("bone_weights: '{name}' is not a mapped bone"));
        }
    }
    Ok(MotionSource {
        automatic,
        cfg,
        tracks,
        meta,
        n,
        fps,
        srcfps,
        rig_info,
    })
}

struct TimeMapping {
    edit: J,
    event: J,
    tell: Option<usize>,
    kept: Vec<usize>,
    times: Vec<f64>,
}
fn map_time(j: &J, meta: &J, tracks: &Tracks, n: usize, srcfps: f64, fps: f64) -> R<TimeMapping> {
    let mut edit = j.clone();
    let mut event = J::Null;
    let mut tell = None;
    let auto_trim = j["source_range"] == J::Null && j["retime"] == J::Null;
    if auto_trim && meta["tracking_status"].s().ok() == Some("insufficient") {
        return fail(
            "no reliable multiview window; check that 2D joints use the camera image size (a generator may resize the start image), inspect flagged frames or provide a verified source_range",
        );
    }
    let reliable = if auto_trim {
        if meta["reliable_range"] != J::Null {
            crate::timeline::pair(&meta["reliable_range"])?
        } else {
            crate::observation::reliable(tracks, n, srcfps)?
        }
    } else {
        [0, n - 1]
    };
    if reliable[1] >= n {
        return fail("reliable_range outside track");
    }
    if auto_trim {
        edit["source_range"] = arr(reliable.map(num));
    }
    if j["timing"] != J::Null {
        if j["retime"] != J::Null {
            return fail("choose game timing or explicit retime anchors");
        }
        let span = crate::timeline::pair(&edit["source_range"])?;
        if span[1] >= n {
            return fail("source_range outside track");
        }
        let timing = crate::input_doc(j, "timing")?;
        let tell_frames = (timing["tell_s"].f()? * fps).round() as usize;
        tell = Some(tell_frames);
        let (onset, hit, info) = crate::observation::event(
            tracks,
            span,
            srcfps,
            j,
            if tell_frames > 0 { 2 } else { 1 },
        )?;
        let a = if tell_frames == 0 {
            onset
        } else {
            onset.max(span[0] + 1).min(hit - 1)
        };
        let keys = crate::stages::timing(&obj([
            ("source_start", num(span[0])),
            ("source_tell", num(a)),
            ("source_hit", num(hit)),
            ("source_end", num(span[1])),
            ("fps", J::Num(fps)),
            ("timing", timing),
        ]))?;
        edit["retime"] = keys["retime"].clone();
        edit["hit_frame"] = keys["hit_frame"].clone();
        edit["source_range"] = arr([keys["retime"].items()?[0].items()?[0].clone(), num(span[1])]);
        event = info;
        event["retime"] = edit["retime"].clone();
    }
    let (kept, times) = crate::timeline::timeline(&edit, n, srcfps, fps)?;
    Ok(TimeMapping {
        edit,
        event,
        tell,
        kept,
        times,
    })
}

fn calibrated_links(m: &Model, cfg: &J, cal: &Tracks, w: &World, mode: &str) -> R<Vec<Link>> {
    let mut links = vec![];
    for b in cfg["bones"].items()? {
        let bone = m.id(b["bone"].s()?)?;
        let tip = m.id(b["tip"].s()?)?;
        let (a, z) = (b["from"].s()?, b["to"].s()?);
        if b["optional"] == J::Bool(true)
            && [a, z]
                .iter()
                .flat_map(|s| s.split('+'))
                .any(|k| !cal.contains_key(k))
        {
            continue;
        }
        let d = track(cal, z, 0.)? - track(cal, a, 0.)?;
        let rest = w[tip].1 - w[bone].1;
        if rest.len() < 1e-8 || (mode != "model_idle" && d.len() < 1e-8) {
            return fail(&format!("degenerate calibration: {a} -> {z}"));
        }
        let side = if b["lateral"] != J::Null {
            let pair = b["lateral"].items()?;
            if pair.len() != 2 {
                return fail("lateral needs two joints");
            }
            let (l, r) = (pair[0].s()?, pair[1].s()?);
            Some((
                l.into(),
                r.into(),
                if mode == "model_idle" {
                    let locate = |name: &str| {
                        cfg["bones"]
                            .items()?
                            .iter()
                            .find_map(|b| {
                                (b["from"].s().ok() == Some(name))
                                    .then(|| m.id(b["bone"].s().ok()?).ok())
                                    .flatten()
                            })
                            .map(|i| w[i].1)
                            .ok_or(
                                "model_idle lateral joint has no corresponding model bone".into(),
                            )
                    };
                    let locate: &dyn Fn(&str) -> R<V> = &locate;
                    match (locate(l), locate(r)) {
                        (Ok(a), Ok(b)) => a - b,
                        _ => track(cal, l, 0.)? - track(cal, r, 0.)?,
                    }
                } else {
                    track(cal, l, 0.)? - track(cal, r, 0.)?
                },
            ))
        } else {
            None
        };
        links.push(Link {
            bone,
            tip,
            from: a.into(),
            to: z.into(),
            cal: if mode == "model_idle" {
                Q::default()
            } else {
                Q::arc(d, rest)
            },
            weight: b["weight"].opt_f(1.)?.clamp(0., 1.),
            side,
        })
    }
    links.sort_by_key(|b| m.order.iter().position(|&i| i == b.bone));
    Ok(links)
}

#[allow(clippy::too_many_arguments)]
fn contact_feet(
    m: &Model,
    cfg: &J,
    meta: &J,
    tracks: &Tracks,
    kept: &[usize],
    n: usize,
    units: f64,
    srcfps: f64,
    speed: f64,
) -> R<Vec<Foot>> {
    let mut feet = vec![];
    for ft in cfg["feet"].list()? {
        let ids = ft["bones"].items()?;
        if ids.len() != 3 {
            return fail("IK needs three nodes");
        }
        let ids = [m.id(ids[0].s()?)?, m.id(ids[1].s()?)?, m.id(ids[2].s()?)?];
        let ancestor = |i: usize, p: usize| {
            std::iter::successors(m.parent[i], |&k| m.parent[k]).any(|k| k == p)
        };
        if !ancestor(ids[1], ids[0]) || !ancestor(ids[2], ids[1]) {
            return fail("invalid IK hierarchy");
        }
        let pt = ft["joint"].s()?;
        let key = ft["contact"].s()?;
        let line = tracks.get(pt).ok_or("missing ankle track")?;
        if meta["contacts"][key] != J::Null && meta["contacts"][key].items()?.len() != n {
            return fail("contact frame count mismatch");
        }
        let low = line.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        let mask = meta["contacts"][key].list()?;
        let span_id: Vec<_> = mask
            .iter()
            .scan(0usize, |id, x| {
                if x.flag().ok() == Some(false) {
                    *id += 1
                }
                Some(*id)
            })
            .collect();
        let contact = kept
            .iter()
            .enumerate()
            .map(|(i, &source)| -> R<bool> {
                if !mask.is_empty() {
                    return mask[source].flag();
                }
                Ok(
                    (line[i].1 - low) * units < cfg["contact_height"].opt_f(0.035)?
                        && (line[i] - line[i.saturating_sub(1)]).len() * units * srcfps < speed,
                )
            })
            .collect::<R<Vec<_>>>()?;
        feet.push(Foot {
            ids,
            key: key.into(),
            contact,
            source_span: kept
                .iter()
                .map(|&i| span_id.get(i).copied().unwrap_or(0))
                .collect(),
            last_source: None,
            goal: None,
            local_pole: pole_local(ft)?,
            pole: ft["pole"].numbers::<3>().unwrap_or([0., 0., 1.]).into(),
        })
    }
    Ok(feet)
}

#[allow(clippy::too_many_arguments)]
fn forward_poses(
    m: &Model,
    base: &[Tr],
    w: &World,
    tracks: &Tracks,
    times: &[f64],
    root: &J,
    scale: f64,
    automatic: bool,
    links: &[Link],
    chains: &[(usize, f64)],
) -> R<Vec<Vec<Tr>>> {
    let mut poses: Vec<Vec<Tr>> = Vec::with_capacity(times.len());
    for &t in times {
        let mut p = base.to_vec();
        if *root != J::Null {
            let id = m.id(root["bone"].s()?)?;
            let src = root["joint"].s()?;
            let d = (track(tracks, src, t)? - track(tracks, src, 0.)?) * scale;
            if automatic {
                for &i in &m.order {
                    if m.parent[i].is_none() {
                        p[i].t = p[i].t + d;
                    }
                }
            } else {
                p[id].t = p[id].t + m.parent[id].map_or(d, |i| w[i].inv_dir(d))
            }
        }
        for b in links {
            let ws = m.world(&p);
            let dir = b
                .cal
                .rot(track(tracks, &b.to, t)? - track(tracks, &b.from, t)?);
            if dir.len() < 1e-9 {
                continue;
            }
            let mut delta = Q::arc(ws[b.tip].1 - ws[b.bone].1, dir);
            if let Some((l, r, ref_side)) = &b.side {
                let normal = dir.unit();
                let current = delta.rot(
                    ws[b.bone]
                        .decomp()
                        .q
                        .rot(w[b.bone].decomp().q.inv().rot(*ref_side)),
                );
                let want = track(tracks, l, t)? - track(tracks, r, t)?;
                let (a, z) = (
                    current - normal * current.dot(normal),
                    want - normal * want.dot(normal),
                );
                if a.len().min(z.len()) > 1e-8 {
                    delta = Q::arc(a, z) * delta
                }
            }
            turn(m, &mut p, &ws, b.bone, Q::default().slerp(delta, b.weight))
        }
        if let Some(prev) = poses.last() {
            for &(i, strength) in chains {
                p[i].q = p[i].q.slerp(prev[i].q, strength)
            }
        }
        poses.push(p);
    }
    Ok(poses)
}

fn shift_root(
    m: &Model,
    p: &mut [Tr],
    ws: &World,
    feet: &[Foot],
    targets: &[Option<V>],
    root: usize,
    automatic: bool,
) {
    let mut shift = V::default();
    for _ in 0..32 {
        let old = shift;
        for (ft, target) in feet.iter().zip(targets) {
            if let Some(goal) = target {
                let [a, b, c] = ft.ids;
                let reach = (ws[a].1 - ws[b].1).len() + (ws[b].1 - ws[c].1).len();
                let d = *goal - ws[a].1 - shift;
                let excess = d.len() - reach * 0.999999;
                if excess > 0. {
                    shift = shift + d.unit() * excess;
                }
            }
        }
        if (shift - old).len() < 1e-9 {
            break;
        }
    }
    if automatic {
        for &i in &m.order {
            if m.parent[i].is_none() {
                p[i].t = p[i].t + shift;
            }
        }
    } else {
        p[root].t = p[root].t + m.parent[root].map_or(shift, |i| ws[i].inv_dir(shift));
    }
}

fn clip_events(
    edit: &J,
    feet: &[Foot],
    goals: &[Vec<Option<V>>],
    span: &[Vec<usize>],
    tell: Option<usize>,
    fps: f64,
    duration: f64,
) -> J {
    let mut events = J::Null;
    if edit["hit_frame"] != J::Null || !feet.is_empty() || tell.is_some() {
        let mut contacts = obj([]);
        for (k, ft) in feet.iter().enumerate() {
            let mut ranges = vec![];
            let mut i = 0;
            while i < goals.len() {
                if goals[i][k].is_none() {
                    i += 1;
                    continue;
                }
                let start = i;
                i += 1;
                while i < goals.len() && span[i][k] == span[start][k] {
                    i += 1
                }
                ranges.push(arr([num(start), num(i - 1)]));
            }
            contacts[format!("#{}", ft.ids[2]).as_str()] = arr(ranges);
        }
        events = obj([
            ("fps", J::Num(fps)),
            ("duration_s", J::Num(duration)),
            ("tell_end_frame", tell.map_or(J::Null, num)),
            ("hit_frame", edit["hit_frame"].clone()),
            (
                "hit_s",
                edit["hit_frame"]
                    .u()
                    .ok()
                    .map_or(J::Null, |i| J::Num(i as f64 / fps)),
            ),
            ("foot_contacts", contacts),
        ]);
    }
    events
}

struct Calibration<'a> {
    fixed: usize,
    swapped: usize,
    cal: Tracks,
    mode: &'a str,
    use_stored: bool,
    cf: Vec<usize>,
    base: Vec<Tr>,
    w: World,
    pair_ratios: Vec<f64>,
    speed: f64,
}
#[allow(clippy::too_many_arguments)]
fn calibrate<'a>(
    m: &Model,
    j: &'a J,
    meta: &J,
    cfg: &J,
    rig_info: &J,
    tracks: &mut Tracks,
    kept: &[usize],
    n: usize,
    automatic: bool,
    srcfps: f64,
) -> R<Calibration<'a>> {
    tracks.retain(|_, v| v.iter().any(|p| p.len().is_finite()));
    let mut fixed = 0;

    for v in tracks.values_mut() {
        for p in v {
            *p = if j["source_space"].s().or_else(|_| meta["space"].s()).ok() == Some("gltf_y_up") {
                *p
            } else {
                axes(cfg, *p)?
            }
        }
    }
    let mode = j["calibration"].s().unwrap_or("auto");
    if !["auto", "track", "model_idle"].contains(&mode) {
        return fail("calibration must be auto, track or model_idle");
    }
    let use_stored =
        meta["calib"] != J::Null && j["calib_frames"] == J::Null && mode != "model_idle";
    if mode == "track" && !use_stored {
        return fail("calibration=track needs tracks.calib");
    }
    let cf = if use_stored {
        meta["calib_frame"]
            .list()?
            .iter()
            .filter_map(|v| v.u().ok().filter(|&i| i < n))
            .collect::<Vec<_>>()
    } else if mode == "model_idle" && j["calib_frames"] == J::Null {
        vec![kept[0]]
    } else {
        crate::timeline::calibration(tracks, j, n, 1)?
    };
    let base = m
        .clip(j["idle_clip"].s().unwrap_or(cfg["base_clip"].s().unwrap_or(
            if mode == "model_idle" {
                "Idle"
            } else {
                "@rest"
            },
        )))?
        .pose(m, 0.);
    let w = m.world(&base);
    let mut pair_ratios = vec![];
    for pair in cfg["root"]["scale_pairs"].list()? {
        let bones = pair["bones"].items()?;
        let joints = pair["joints"].items()?;
        if bones.len() != 2 || joints.len() != 2 {
            return fail("scale pairs need two bones and two joints");
        }
        let model = (w[m.id(bones[0].s()?)?].1 - w[m.id(bones[1].s()?)?].1).len();
        let mut ratios = vec![];
        for &f in if cf.is_empty() { &kept[..1] } else { &cf } {
            let length = (track(tracks, joints[0].s()?, f as f64)?
                - track(tracks, joints[1].s()?, f as f64)?)
            .len();
            if model > 1e-8 && length > 1e-8 {
                ratios.push(model / length)
            }
        }
        if let Some(r) = crate::timeline::median(ratios) {
            pair_ratios.push(r)
        }
    }
    let mut cal = Tracks::new();
    for (name, line) in tracks.iter_mut() {
        let v = if use_stored && meta["calib"][name.as_str()] != J::Null {
            let p = point(&meta["calib"][name.as_str()])?;
            if j["source_space"].s().or_else(|_| meta["space"].s()).ok() == Some("gltf_y_up") {
                p
            } else {
                axes(cfg, p)?
            }
        } else {
            crate::timeline::center(line, if cf.is_empty() { &kept[..1] } else { &cf }).or_else(
                |_| {
                    let mut valid = line.clone();
                    fill(&mut valid)?;
                    crate::timeline::center(&valid, if cf.is_empty() { &kept[..1] } else { &cf })
                },
            )?
        };
        cal.insert(name.clone(), vec![v]);
        *line = kept.iter().map(|&i| line[i]).collect();
        fixed += fill(line)?;
    }
    if automatic {
        let names = if cal.contains_key("hip.L") {
            ["hip.L", "hip.R"]
        } else {
            ["back_left_thai", "back_right_thai"]
        };
        let nodes = &rig_info["nodes"];
        if let (Ok(l), Ok(r), Some(a), Some(b)) = (
            nodes[names[0]].s(),
            nodes[names[1]].s(),
            cal.get(names[0]),
            cal.get(names[1]),
        ) {
            let model = m.world(&m.clip(cfg["base_clip"].s()?)?.pose(m, 0.));
            let target = model[m.id(l)?].1 - model[m.id(r)?].1;
            let source = a[0] - b[0];
            let flat = |d: V| V(d.0, 0., d.2);
            if flat(source).len() > 1e-8 && flat(target).len() > 1e-8 {
                let u = flat(source).unit();
                let v = flat(target).unit();
                let yaw = u.cross(v).1.atan2(u.dot(v));
                let (s, c) = yaw.sin_cos();
                for line in cal.values_mut().chain(tracks.values_mut()) {
                    for p in line {
                        *p = V(c * p.0 + s * p.2, p.1, -s * p.0 + c * p.2)
                    }
                }
            }
        }
    }
    let swapped = fix_swaps(tracks, &cfg["swap_groups"], kept.len())?.len();
    let stature = crate::observation::extent(tracks, 1).unwrap_or(1.);
    let spike = cfg["spike_distance"].opt_f(if automatic { 0.10 * stature } else { 0.12 })?;
    let speed = cfg["fast_speed"].opt_f(if automatic { 0.5 * stature } else { 0.6 })?;
    if spike <= 0. || speed <= 0. {
        return fail("positive cleanup thresholds required");
    }
    for v in tracks.values_mut() {
        let original = v.clone();
        for t in 1..v.len().saturating_sub(1) {
            let (a, b, c) = (original[t - 1], original[t], original[t + 1]);
            if (a - b).len().min((c - b).len()) > spike && (a - c).len() < spike {
                v[t] = V(f64::NAN, 0., 0.)
            }
        }
        fixed += fill(v)?;
        let original = v.clone();
        for t in 1..v.len().saturating_sub(1) {
            let (a, b, c) = (original[t - 1], original[t], original[t + 1]);
            let speed_now = (c - a).len() * srcfps / 2.;
            v[t] = b.lerp(a.lerp(c, 0.5), if speed_now > speed { 0.08 } else { 0.28 })
        }
    }
    Ok(Calibration {
        fixed,
        swapped,
        cal,
        mode,
        use_stored,
        cf,
        base,
        w,
        pair_ratios,
        speed,
    })
}

fn contact_goals(
    m: &Model,
    poses: &[Vec<Tr>],
    markers: &[usize],
    feet: &mut [Foot],
    w: &World,
    starts_idle: bool,
    ends_idle: bool,
) -> (Vec<Vec<Option<V>>>, Vec<Vec<usize>>) {
    let mut goals = vec![vec![None; feet.len()]; poses.len()];
    let mut span = vec![vec![0usize; feet.len()]; poses.len()];
    for (frame, p) in poses.iter().enumerate() {
        let i = markers[frame];
        let ws = m.world(p);
        for (k, ft) in feet.iter_mut().enumerate() {
            if ft.last_source.is_some_and(|prev| {
                ft.source_span[prev] != ft.source_span[i] || ft.contact[prev..=i].contains(&false)
            }) {
                ft.goal = None;
            }
            ft.last_source = Some(i);
            if ft.contact[i]
                || (starts_idle && frame == 0)
                || (ends_idle && frame + 1 == poses.len())
            {
                let ankle = ws[ft.ids[2]].1;
                if ft.goal.is_none() {
                    span[frame][k] = frame + 1;
                } else if frame > 0 {
                    span[frame][k] = span[frame - 1][k];
                }
                goals[frame][k] =
                    Some(*ft.goal.get_or_insert(V(ankle.0, w[ft.ids[2]].1.1, ankle.2)));
            } else {
                ft.goal = None;
            }
        }
    }
    (goals, span)
}

#[allow(clippy::too_many_arguments)]
fn blend_idle(
    m: &Model,
    poses: &mut [Vec<Tr>],
    base: &[Tr],
    w: &World,
    feet: &[Foot],
    markers: &[usize],
    root_id: Option<usize>,
    fps: f64,
    duration: f64,
    into: f64,
    from: f64,
    automatic: bool,
    preserve: impl Fn(&mut [Tr]),
) -> Option<(usize, usize, usize)> {
    let anchor = feet
        .iter()
        .enumerate()
        .filter_map(|(k, ft)| {
            let mut active = markers
                .iter()
                .enumerate()
                .filter(|(_, i)| ft.contact[**i])
                .map(|(i, _)| i);
            let last = active.next_back()?;
            Some((last, active.count() + 1, k))
        })
        .max();
    let mut offset = V::default();
    if let Some((last, _, k)) = anchor {
        let mut first = last;
        while first > 0
            && feet[k].contact[markers[first - 1]..=markers[first]]
                .iter()
                .all(|&v| v)
        {
            first -= 1
        }
        let id = feet[k].ids[2];
        let shift = m.world(&poses[first])[id].1 - w[id].1;
        offset = V(shift.0, 0., shift.2);
    }
    for (frame, p) in poses.iter_mut().enumerate() {
        let seconds = frame as f64 / fps;
        let entering = if into > 0. {
            1. - crate::timeline::smoothstep(seconds / into)
        } else {
            0.
        };
        let leaving = if from < duration {
            crate::timeline::smoothstep((seconds - from) / (duration - from))
        } else {
            0.
        };
        let weight = entering.max(leaving);
        if weight > 0. {
            for (id, node) in p.iter_mut().enumerate() {
                let mut target = base[id];
                if Some(id) == root_id && leaving > 0. {
                    target.t = target.t + m.parent[id].map_or(offset, |i| w[i].inv_dir(offset));
                }
                node.q = node.q.slerp(target.q, weight);
                node.t = node.t.lerp(target.t, weight);
                node.s = node.s.lerp(target.s, weight)
            }
        }
        if automatic {
            preserve(p)
        }
    }
    anchor
}

pub(crate) fn lowest(m: &Model, world: &World) -> f64 {
    m.meshes
        .iter()
        .flat_map(|mesh| mesh.skin(world))
        .map(|v| v.1)
        .fold(f64::INFINITY, f64::min)
}

#[allow(clippy::too_many_arguments)]
fn solve_constraints(
    m: &Model,
    j: &J,
    qa_cfg: &J,
    chains: &[(usize, f64)],
    poses: &mut [Vec<Tr>],
    feet: &[Foot],
    goals: &[Vec<Option<V>>],
    root_id: Option<usize>,
    automatic: bool,
    fps: f64,
    w: &World,
    floor: f64,
    warnings: &mut Vec<J>,
) -> R<(f64, f64, usize, ReachMiss, Vec<J>)> {
    let targets_ik = j["ik_targets"]
        .list()?
        .iter()
        .map(|v| crate::constraints::Target::read(m, v, poses.len()))
        .collect::<R<Vec<_>>>()?;
    let mut limits = vec![];
    if j["clamp_limits"] == J::Bool(true) {
        for l in qa_cfg["limits"].list()? {
            let lo = l["min_deg"].opt_f(0.)?.max(0.);
            let hi = l["max_deg"].f()?.min(180.);
            if lo > hi {
                return fail("invalid rest-relative joint limit");
            }
            limits.push((m.id(l["bone"].s()?)?, lo, hi));
        }
    }
    let apparel = if j["resolve_apparel"] == J::Bool(true) {
        Some(crate::constraints::Apparel::read(m, qa_cfg, chains)?)
    } else {
        None
    };
    let mut residual: f64 = 0.;
    let mut contact_frames = 0;
    let mut max_lift = 0f64;
    // foot contacts the root shift left out of reach, and each ik_targets goal's
    let mut feet_miss = ReachMiss::default();
    let mut ik_miss = vec![ReachMiss::default(); targets_ik.len()];
    let blend = (fps * 0.1).round().max(1.) as usize;
    for (frame, p) in poses.iter_mut().enumerate() {
        if let Some(a) = &apparel {
            a.apply(m, p)
        }
        for &(i, lo, hi) in &limits {
            crate::constraints::limit(m, p, i, lo, hi)
        }
        let ws = m.world(p);
        let targets: Vec<_> = feet
            .iter()
            .enumerate()
            .map(|(k, ft)| {
                if goals[frame][k].is_some() || !automatic {
                    return goals[frame][k];
                }
                let nearest = (frame.saturating_sub(blend)..=(frame + blend).min(goals.len() - 1))
                    .filter_map(|f| goals[f][k].map(|g| (f.abs_diff(frame), g)))
                    .min_by_key(|v| v.0);
                nearest.filter(|(d, _)| *d < blend).map(|(d, g)| {
                    ws[ft.ids[2]]
                        .1
                        .lerp(g, crate::timeline::smoothstep(1. - d as f64 / blend as f64))
                })
            })
            .collect();
        if let Some(root) = root_id {
            shift_root(m, p, &ws, feet, &targets, root, automatic);
        }
        for (ft, target) in feet.iter().zip(&targets) {
            if let Some(goal) = target {
                let pole = if ft.local_pole {
                    m.parent[ft.ids[0]].map_or(ft.pole, |i| {
                        (ws[i].decomp().q * w[i].decomp().q.inv()).rot(ft.pole)
                    })
                } else {
                    ft.pole
                };
                feet_miss.add(frame, ik(m, p, ft.ids, *goal, pole, ft.local_pole));
            }
        }
        if automatic || qa_cfg["floor_y"] != J::Null {
            let lift = (floor - lowest(m, &m.world(p))).max(0.);
            max_lift = max_lift.max(lift);
            for &i in &m.order {
                if m.parent[i].is_none() {
                    p[i].t.1 += lift;
                }
            }
        }
        for (target, miss) in targets_ik.iter().zip(&mut ik_miss) {
            miss.add(frame, target.apply(m, p, frame));
        }
        // IK and authored limits can conflict. Score residuals on the bounded exported pose.
        if !feet.is_empty() || !targets_ik.is_empty() {
            for &(i, lo, hi) in &limits {
                crate::constraints::limit(m, p, i, lo, hi)
            }
        }
        let final_world = m.world(p);
        for (k, ft) in feet.iter().enumerate() {
            if let Some(goal) = goals[frame][k] {
                let delta = final_world[ft.ids[2]].1 - goal;
                residual = residual.max(delta.len());
                contact_frames += 1;
            }
        }
        crate::tick()?
    }
    if let Some(frames) = feet_miss.ranges() {
        warnings.push(st(&format!(
            "retarget foot contacts: out of reach by up to {:.4} model units on frames {frames} even after shifting the root (the contacts lie farther apart than the legs span); the legs were clamped (no bone stretch), so check the foot contacts (source_contact_frames) or the root mapping",
            feet_miss.max
        )));
    }
    let mut ik_report = vec![];
    for (target, miss) in targets_ik.iter().zip(&ik_miss) {
        let (a, b) = target.frames();
        let mut row = obj([
            ("bones", arr(target.bones().map(|i| st(&m.names[i])))),
            ("frames", arr([num(a), num(b)])),
        ]);
        miss.fill(&mut row);
        ik_report.push(row);
    }
    Ok((max_lift, residual, contact_frames, feet_miss, ik_report))
}
