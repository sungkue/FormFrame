use crate::kinematics::{range, vec3, weight};
use crate::{R, fail, json::*, math::*, model::*, timeline::smoothstep, tracks::rate};
use std::path::Path;

fn blend(a: Tr, b: Tr, w: f64) -> Tr {
    Tr {
        q: a.q.slerp(b.q, w),
        t: a.t.lerp(b.t, w),
        s: a.s.lerp(b.s, w),
    }
}
fn opposite(name: &str) -> Option<String> {
    for (l, r) in [(".L", ".R"), ("_L", "_R"), (".l", ".r"), ("_l", "_r")] {
        for (a, b) in [(l, r), (r, l)] {
            if let Some(base) = name.strip_suffix(a) {
                return Some(format!("{base}{b}"));
            }
        }
    }
    for (a, b) in [
        ("Left", "Right"),
        ("Right", "Left"),
        ("left", "right"),
        ("right", "left"),
    ] {
        if name.contains(a) {
            return Some(name.replacen(a, b, 1));
        }
    }
    None
}

/// Resample pose sequence according to piecewise-linear `[source_frame, output_frame]` pairs.
fn retime_poses(m: &Model, poses: &[Vec<Tr>], spec: &J) -> R<Vec<Vec<Tr>>> {
    let n = poses.len();
    let mut keys: Vec<[f64; 2]> = Vec::new();
    for item in spec.items()? {
        let p = item.numbers::<2>()?;
        if !p[0].is_finite() || !p[1].is_finite() || p[0] < 0.0 || p[1] < 0.0 {
            return fail("retime frames must be non-negative");
        }
        if p[0] > (n.saturating_sub(1)) as f64 + 1e-6 {
            return fail("retime source frame outside clip range");
        }
        if let Some(prev) = keys.last()
            && (p[0] <= prev[0] || p[1] <= prev[1])
        {
            return fail("retime pairs must strictly increase");
        }
        keys.push(p);
    }
    if keys.len() < 2 {
        return fail("retime requires at least two [source, output] pairs");
    }
    if keys[0][1] > 0.0 && keys[0][0] > 0.0 {
        keys.insert(0, [0.0, 0.0]);
    }
    let last_out = keys.last().unwrap()[1].round() as usize;
    let new_n = last_out + 1;
    if new_n < 2 || new_n > 36001 || new_n.saturating_mul(m.rest.len()) > 1_000_000 {
        return fail("retimed clip exceeds pose budget");
    }
    let mut out = Vec::with_capacity(new_n);
    for f in 0..new_n {
        let of = f as f64;
        let src_f = if of <= keys[0][1] {
            keys[0][0]
        } else if of >= keys.last().unwrap()[1] {
            keys.last().unwrap()[0]
        } else {
            let idx = keys
                .partition_point(|k| k[1] <= of)
                .clamp(1, keys.len() - 1);
            let (a, b) = (keys[idx - 1], keys[idx]);
            let u = ((of - a[1]) / (b[1] - a[1]).max(1e-9)).clamp(0.0, 1.0);
            a[0] + (b[0] - a[0]) * u
        };
        let lo = (src_f.floor() as usize).min(n - 1);
        let hi = (lo + 1).min(n - 1);
        let u = (src_f - lo as f64).clamp(0.0, 1.0);
        let mut frame = Vec::with_capacity(m.rest.len());
        for j in 0..m.rest.len() {
            frame.push(blend(poses[lo][j], poses[hi][j], u));
        }
        out.push(frame);
    }
    Ok(out)
}

/// Apply Gaussian quaternion smoothing over targeted frame spans and bones while protecting impact frames.
fn apply_smooth_spans(m: &Model, poses: &mut [Vec<Tr>], spans: &J) -> R<()> {
    use std::collections::BTreeSet;
    let n = poses.len();
    for sp in spans.list()? {
        let (from, to) = range(sp, n)?;
        let sigma = sp["sigma"].opt_f(1.4)?;
        if !(0.1..=12.0).contains(&sigma) {
            return fail("smooth_spans sigma must be within 0.1..=12.0");
        }
        let margin = sp["hit_protect_margin"].opt_u(1)?;
        if margin > 10 {
            return fail("hit_protect_margin must be 0..=10");
        }
        let mut protected = BTreeSet::new();
        for hf in sp["hit_protect_frames"].list()? {
            let f = hf.u()?;
            if f < n {
                for k in f.saturating_sub(margin)..=(f + margin).min(n - 1) {
                    protected.insert(k);
                }
            }
        }
        let targets: Vec<usize> = if let Ok(bname) = sp["bone"].s() {
            vec![m.id(bname)?]
        } else {
            (0..m.rest.len()).collect()
        };
        let radius = (sigma * 3.0).ceil() as usize;
        let span_len = to - from;
        for id in targets {
            let input: Vec<Q> = poses.iter().map(|p| p[id].q).collect();
            let mut filtered = Vec::with_capacity(n);
            for i in 0..n {
                let mut xyz = V::default();
                let mut w = 0.0;
                for k in i.saturating_sub(radius)..=(i + radius).min(n - 1) {
                    let sign = if input[i].dot(input[k]) < 0.0 {
                        -1.0
                    } else {
                        1.0
                    };
                    let weight = sign * (-0.5 * (k.abs_diff(i) as f64 / sigma).powi(2)).exp();
                    xyz = xyz + input[k].0 * weight;
                    w += input[k].1 * weight;
                }
                filtered.push(Q(xyz, w).unit());
            }
            for i in from..=to {
                if protected.contains(&i) {
                    continue;
                }
                let mut q = filtered[i];
                if let Some(&anchor) = protected.iter().min_by_key(|&&p| i.abs_diff(p)) {
                    let dist = i.abs_diff(anchor) as f64;
                    let weight = (-0.5 * (dist / sigma).powi(2)).exp();
                    q = (Q::default().slerp(input[anchor] * filtered[anchor].inv(), weight) * q)
                        .unit();
                }
                let edge_w = if span_len >= 4 {
                    let edge = (i.abs_diff(from).min(i.abs_diff(to)) + 1) as f64;
                    (edge / 2.0).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                poses[i][id].q = input[i].slerp(q, edge_w).unit();
            }
        }
    }
    Ok(())
}

pub(crate) fn metadata(src: &J, clip: &Clip, n: usize, fps: f64) -> R<(J, J)> {
    let mut events = src["extras"]["formframe_events"].clone();
    let mut qa = clip.qa.clone();
    if let J::Obj(_) = &events {
        let old = rate(&events["fps"], fps)?;
        let frame = |i: usize| num(((i as f64 * fps / old).round() as usize).min(n - 1));
        for k in ["tell_end_frame", "hit_frame"] {
            if let Ok(i) = events[k].u() {
                events[k] = frame(i);
            }
        }
        if let Ok(i) = events["hit_frame"].u() {
            events["hit_s"] = J::Num(i as f64 / fps);
        }
        if let J::Obj(feet) = &mut events["foot_contacts"] {
            for spans in feet.values_mut() {
                let mut remapped = vec![];
                for span in spans.items()? {
                    let [a, b] = crate::timeline::pair(span)?;
                    // Match the nearest source frame used by contact-mask resampling.
                    let boundary =
                        |f: usize| (((f as f64 - 0.5) * fps / old).ceil() as usize).min(n);
                    let lo = boundary(a);
                    let hi = boundary(b.saturating_add(1));
                    if lo < hi {
                        remapped.push(arr([num(lo), num(hi - 1)]));
                    }
                }
                *spans = arr(remapped);
            }
        }
        events["fps"] = J::Num(fps);
        events["duration_s"] = J::Num((n - 1) as f64 / fps);
    }
    if let Ok(old) = qa["fps"].f()
        && old != fps
    {
        for k in ["hit_frame", "tell_frames"] {
            if let Ok(i) = qa[k].u() {
                qa[k] = num(((i as f64 * fps / old).round() as usize).min(n - 1));
            }
        }
        if let J::Arr(feet) = &mut qa["feet"] {
            for foot in feet {
                for k in ["contacts", "contact_ids"] {
                    if let J::Arr(values) = &foot[k]
                        && !values.is_empty()
                    {
                        foot[k] = arr((0..n).map(|i| {
                            values[((i as f64 * old / fps).round() as usize).min(values.len() - 1)]
                                .clone()
                        }));
                    }
                }
            }
        }
        qa["fps"] = J::Num(fps);
    }
    Ok((events, qa))
}

/// Poses for frames 0..=last of every bone fit the clip budget.
fn pose_budget(last: f64, m: &Model) -> R<()> {
    let max = crate::validate::MAX_FRAMES;
    if last > max as f64 || ((last as usize) + 1).saturating_mul(m.rest.len()) > 1_000_000 {
        return fail(&format!(
            "clip-edit: last frame {last} with {} bones is over the pose budget (last frame <= {max}, frames x bones <= 1000000); shorten the clip or lower fps",
            m.rest.len()
        ));
    }
    Ok(())
}
pub fn edit(m: &Model, j: &J) -> R<J> {
    if m.rest.is_empty() {
        return fail("clip-edit needs at least one node");
    }
    let has_source = j["source_clip"] != J::Null;
    let has_keyposes = j["keyposes"] != J::Null;
    let has_6dof = j["solve_6dof"] != J::Null;
    if !has_source && !has_keyposes && !has_6dof {
        return fail("clip-edit requires source_clip, keyposes, or solve_6dof");
    }
    let fps = rate(&j["fps"], 30.)?;
    let mut max_morph_f = 0usize;
    for entry in j["morph_keys"].list()? {
        for key in entry["keys"].items()? {
            max_morph_f = max_morph_f.max(key.items()?.first().ok_or("empty morph key")?.u()?);
        }
    }

    let (src_clip, src_anim) = if has_source {
        let source = j["source_clip"].s()?;
        let clip = m.clip(source)?;
        let anim = if source == "@rest" {
            None
        } else {
            Some(m.animation(source)?)
        };
        (Some(clip), anim)
    } else {
        (None, None)
    };

    let mut applied = vec![];
    let mut warnings = vec![];
    let mut keypose_ik_report = vec![];
    let mut poses = if has_keyposes {
        let base_poses = if let Some(ref clip) = src_clip {
            let mut last = (clip.duration * fps).round().max(max_morph_f as f64);
            if let Ok(req_n) = j["frames"].u() {
                last = last.max(req_n.saturating_sub(1) as f64);
            }
            pose_budget(last, m)?;
            let bn = (last as usize).max(usize::from(clip.duration > 0.)) + 1;
            Some(
                (0..bn)
                    .map(|i| {
                        clip.pose(
                            m,
                            if i + 1 == bn && clip.duration > 0.0 {
                                clip.duration
                            } else {
                                i as f64 / fps
                            },
                        )
                    })
                    .collect::<Vec<_>>(),
            )
        } else {
            None
        };
        let (syn, sn, ik_rows) =
            crate::pose_synth::synthesize(m, base_poses.as_deref(), j, fps, &mut warnings)?;
        keypose_ik_report = ik_rows;
        if max_morph_f >= sn {
            return fail("morph_keys exceed synthesized keyposes frame range");
        }
        applied.push(st("keyposes"));
        syn
    } else if has_source {
        let clip = src_clip.as_ref().unwrap();
        let mut last = (clip.duration * fps).round().max(max_morph_f as f64);
        if let Ok(req_n) = j["frames"].u() {
            last = last.max(req_n.saturating_sub(1) as f64);
        }
        pose_budget(last, m)?;
        let n = (last as usize).max(usize::from(clip.duration > 0.)) + 1;
        (0..n)
            .map(|i| {
                clip.pose(
                    m,
                    if i + 1 == n && clip.duration > 0.0 {
                        clip.duration
                    } else {
                        i as f64 / fps
                    },
                )
            })
            .collect()
    } else {
        // The clip covers the solve's start offset too (solve_6dof.t0).
        let dur_req =
            j["solve_6dof"]["t0"].opt_f(0.0)? + j["solve_6dof"]["duration_s"].opt_f(5.0)?;
        let mut last = (dur_req * fps).round().max(max_morph_f as f64);
        if let Ok(req_n) = j["frames"].u() {
            last = last.max(req_n.saturating_sub(1) as f64);
        }
        pose_budget(last, m)?;
        let n = (last as usize).max(1) + 1;
        vec![m.rest.clone(); n]
    };
    if j["retime"] != J::Null {
        poses = retime_poses(m, &poses, &j["retime"])?;
        applied.push(st("retime"));
    }
    for entry in j["append_clips"].list()? {
        let clip = m.clip(entry["clip"].s()?)?;
        let count =
            ((clip.duration * fps).round() as usize).max(usize::from(clip.duration > 0.)) + 1;
        let inertialize = entry["transition_mode"].s().unwrap_or("inertialize") == "inertialize";
        if count == 1 && inertialize {
            warnings.push(st(
                "append_clips added no frames: source clip has zero duration",
            ));
            continue;
        }
        let total = poses.len().saturating_add(count - usize::from(inertialize));
        if total > 36001 || total.saturating_mul(m.rest.len()) > 1_000_000 {
            return fail("clip exceeds pose budget");
        }
        let mut appended: Vec<_> = (0..count)
            .map(|i| clip.pose(m, (i as f64 / fps).min(clip.duration)))
            .collect();
        if inertialize {
            let last = poses.len() - 1;
            let transition = crate::anim_layers::Inertial::new(
                &poses[last.saturating_sub(1)],
                &poses[last],
                &appended[0],
                &appended[1.min(count - 1)],
                1. / fps,
                entry["transition_frames"].opt_u(8)? as f64 / fps,
            );
            for (i, pose) in appended.iter_mut().enumerate().skip(1) {
                transition.apply(pose, i as f64 / fps);
            }
        }
        poses.extend(appended.into_iter().skip(usize::from(inertialize)));
        applied.push(st("append_clips"));
    }
    let n = poses.len();
    let layer = &j["layer"];
    if *layer != J::Null {
        let external = layer["model"]
            .s()
            .ok()
            .map(|p| Model::rig(Path::new(p)))
            .transpose()?;
        let other = external.as_ref().unwrap_or(m);
        let overlay = other.clip(layer["clip"].s()?)?;
        let same_layout =
            external.is_none() || (other.names == m.names && other.parent == m.parent);
        let mut mapped = vec![None; m.rest.len()];
        for k in layer["bones"].items()? {
            let name = k.s()?;
            mapped[m.id(name)?] = Some(other.id(name)?);
        }
        if layer["include_children"] == J::Bool(true) {
            for &i in &m.order {
                if mapped[i].is_none() && m.parent[i].is_some_and(|p| mapped[p].is_some()) {
                    mapped[i] = Some(if same_layout {
                        i
                    } else {
                        other.id(&m.names[i])?
                    });
                }
            }
        }
        let w = weight(&layer["weight"])?;
        for (f, pose) in poses.iter_mut().enumerate() {
            let p = overlay.pose(other, f as f64 / fps);
            for (i, k) in mapped.iter().enumerate() {
                if let Some(k) = k {
                    pose[i] = blend(pose[i], p[*k], w)
                }
            }
        }
        applied.push(st("layer"));
    }
    for d in j["deltas"].list()? {
        let i = m.id(d["bone"].s()?)?;
        let (a, b) = range(d, n)?;
        if d["rot_deg"] == J::Null && d["trans"] == J::Null {
            return fail("delta needs rot_deg or trans");
        }
        let q = Q::from_euler_zyx_deg(vec3(&d["rot_deg"])?);
        let t = vec3(&d["trans"])?;
        let ease = |f: usize, k: usize| {
            if k == 0 {
                1.
            } else {
                smoothstep(f as f64 / k as f64)
            }
        };
        let (ein, eout) = (d["ease_in_f"].opt_u(0)?, d["ease_out_f"].opt_u(0)?);
        for (f, p) in poses[a..=b].iter_mut().enumerate() {
            let w = ease(f, ein).min(ease(b - a - f, eout));
            p[i].q = (p[i].q * Q::default().slerp(q, w)).unit();
            p[i].t = p[i].t + t * w;
        }
        applied.push(st("delta"));
    }
    for hand in j["hand_poses"].list()? {
        let left = hand["side"].s()? == "L";
        let preset = hand["preset"].s()?;
        let w = weight(&hand["strength"])?;
        let curl_strength = hand["curl_strength"].opt_f(0.8)?;
        if !(0.0..=1.).contains(&curl_strength) {
            return fail("hand_poses curl_strength must be within 0..1");
        }
        let (a, b) = range(hand, n)?;
        let mut found = false;
        for (i, name) in m.names.iter().enumerate() {
            let s = name.to_lowercase();
            if crate::model::side(name) != Some(left)
                || !crate::reach::FINGER_WORDS.iter().any(|k| s.contains(k))
            {
                continue;
            }
            let curl = crate::reach::finger_curl(preset, &s, curl_strength)?;
            for p in &mut poses[a..=b] {
                p[i].q = p[i].q.slerp(m.rest[i].q * curl, w)
            }
            found = true;
        }
        if found {
            applied.push(st("hand_pose"))
        } else {
            warnings.push(st(&format!(
                "no finger bones for side {}",
                hand["side"].s()?
            )))
        }
    }
    if j["breathing"] != J::Null || j["idle_sway"] != J::Null || j["look_at"] != J::Null {
        let roles = crate::pose_synth::RigRoles::resolve(m);
        if crate::micro_motion::apply_breathing(m, &roles, &mut poses, fps, &j["breathing"])? {
            applied.push(st("breathing"));
        }
        if crate::micro_motion::apply_idle_sway(m, &roles, &mut poses, fps, &j["idle_sway"])? {
            applied.push(st("idle_sway"));
        }
        if crate::micro_motion::apply_look_at(m, &roles, &mut poses, fps, &j["look_at"])? {
            applied.push(st("look_at"));
        }
    }
    if !j["smooth_spans"].list()?.is_empty() {
        apply_smooth_spans(m, &mut poses, &j["smooth_spans"])?;
        applied.push(st("smooth_spans"));
    }
    let solve_6dof_report = if has_6dof {
        let spec = &j["solve_6dof"];
        let node = if spec["bone"] != J::Null {
            m.id(spec["bone"].s()?)?
        } else {
            crate::shot_beats::root_bone(m).unwrap_or(0)
        };
        let compose_mode = spec["mode"].s().unwrap_or("replace");
        if !matches!(compose_mode, "replace" | "compose") {
            return fail("solve_6dof.mode must be 'replace' or 'compose'");
        }
        let dur = (n.saturating_sub(1) as f64) / fps - spec["t0"].opt_f(0.0)?;
        let traj = crate::dynamics::solver6dof::solve(spec, fps, dur)?;
        let frame_trs = traj.sample_frames(fps, n);
        for (pose, &tr) in poses.iter_mut().zip(&frame_trs) {
            if compose_mode == "compose" {
                pose[node].t = pose[node].t + pose[node].q.rot(tr.t);
                pose[node].q = (pose[node].q * tr.q).unit();
            } else {
                pose[node].t = tr.t;
                pose[node].q = tr.q;
            }
        }
        applied.push(st("solve_6dof"));
        warnings.extend(traj.warnings("solve_6dof").iter().map(|w| st(w)));
        Some(traj.report)
    } else {
        None
    };
    let (mut events, mut qa) = match (&src_clip, src_anim) {
        (Some(clip), Some(src)) => metadata(src, clip, n, fps)?,
        _ => (J::Null, J::Null),
    };
    if j["mirror"] == J::Bool(true) {
        let mut ids = std::collections::BTreeMap::new();
        for (i, name) in m.names.iter().enumerate() {
            ids.entry(name.as_str())
                .and_modify(|id| *id = None)
                .or_insert(Some(i));
        }
        let pairs = m
            .names
            .iter()
            .enumerate()
            .map(
                |(i, name)| match opposite(name).and_then(|key| ids.get(key.as_str()).copied()) {
                    None => Ok(i),
                    Some(Some(other)) => Ok(other),
                    Some(None) => fail("ambiguous mirrored bone name"),
                },
            )
            .collect::<R<Vec<_>>>()?;
        let mirror_name = |name: &str| -> R<J> { Ok(st(&format!("#{}", pairs[m.id(name)?]))) };
        if let J::Obj(feet) = &events["foot_contacts"] {
            let mut swapped = obj([]);
            for (name, v) in feet {
                swapped[mirror_name(name)?.s()?] = v.clone();
            }
            events["foot_contacts"] = swapped;
        }
        if let J::Obj(_) = &qa {
            if let J::Arr(feet) = &mut qa["feet"] {
                for foot in feet {
                    foot["bone"] = mirror_name(foot["bone"].s()?)?;
                }
            }
            if let Ok(name) = qa["event_marker"].s() {
                qa["event_marker"] = mirror_name(name)?;
            }
        }
        for pose in &mut poses {
            let src = pose.clone();
            for (p, &k) in pose.iter_mut().zip(&pairs) {
                *p = src[k];
                p.t.0 = -p.t.0;
                p.q.0.1 = -p.q.0.1;
                p.q.0.2 = -p.q.0.2;
            }
        }
        applied.push(st("mirror"));
    }
    let additive = crate::anim_layers::Additive::parse(m, &j["additive_layers"])?;
    for layer in &additive {
        for (frame, pose) in poses.iter_mut().enumerate() {
            layer.apply(m, pose, frame as f64, fps);
        }
    }
    if !additive.is_empty() {
        applied.push(st("additive_layers"));
    }
    let ik_report = crate::reach::apply_ik_targets(m, &mut poses, &j["ik_targets"], &mut warnings)?;
    if ik_report.is_some() {
        applied.push(st("ik_targets"));
    }
    if j["loop_blend_frames"] != J::Null {
        let count = j["loop_blend_frames"].u()?.min(n.saturating_sub(1));
        if j["loop_blend_frames"].u()? == 0 {
            return fail("loop_blend_frames must be positive");
        }
        let first = poses[0].clone();
        for (k, pose) in poses[n - count..].iter_mut().enumerate() {
            let w = smoothstep((k + 1) as f64 / count as f64);
            for (p, &start) in pose.iter_mut().zip(&first) {
                *p = blend(*p, start, w)
            }
        }
        applied.push(st("loop_blend"));
    }
    let unit_cm = 100. * crate::input_doc(j, "config")?["meters_per_unit"].opt_f(1.)?;
    let auto = j["auto_apply_safe"] == J::Bool(true);
    let bake_keys = j["bake_to_clip"] == J::Bool(true);
    if auto && j["verify_with_gate"] != J::Bool(true) {
        return fail("auto_apply_safe requires verify_with_gate");
    }
    if bake_keys && j["reach_ik"].list()?.is_empty() {
        return fail("bake_to_clip requires non-empty reach_ik");
    }
    let base = poses.clone();
    let tolerance = if j["compress_tol_deg"] != J::Null {
        let deg = j["compress_tol_deg"].f()?;
        let meters = j["compress_tol_m"].opt_f(0.001)?;
        let units = crate::input_doc(j, "config")?["meters_per_unit"]
            .opt_f(qa["meters_per_unit"].opt_f(1.)?)?;
        if deg < 0. || meters < 0. || units <= 0. {
            return fail("invalid compression tolerance or units");
        }
        applied.push(st("compress"));
        Some((deg, meters / units))
    } else {
        None
    };
    let mut morph = std::collections::BTreeMap::new();
    let mut authored = std::collections::BTreeSet::new();
    for entry in j["morph_keys"].list()? {
        let node = m.id(entry["node"].s()?)?;
        let target = entry["target"].u()?;
        let defaults = m.morph_defaults(node)?;
        let width = defaults.len();
        if target >= width || !authored.insert((node, target)) {
            return fail("duplicate or invalid morph target");
        }
        if width.saturating_mul(n) > 4000000 {
            return fail("morph clip exceeds sample budget");
        }
        let values = morph.entry(node).or_insert_with(|| {
            (0..n)
                .flat_map(|f| {
                    if let Some(ref clip) = src_clip {
                        clip.weights(node, f as f64 / fps, &defaults)
                    } else {
                        defaults.clone()
                    }
                    .into_iter()
                    .map(|v| v as f32)
                })
                .collect::<Vec<_>>()
        });
        let keys = entry["keys"]
            .items()?
            .iter()
            .map(|k| k.numbers::<2>())
            .collect::<R<Vec<_>>>()?;
        if keys.is_empty() || keys.windows(2).any(|s| s[0][0] >= s[1][0]) {
            return fail("morph frames must increase");
        }
        for (f, row) in values.chunks_exact_mut(width).enumerate() {
            let hi = keys
                .partition_point(|k| k[0] < (f as f64))
                .min(keys.len() - 1);
            let a = keys[hi.saturating_sub(1)];
            let b = keys[hi];
            let u = if b[0] > a[0] {
                ((f as f64 - a[0]) / (b[0] - a[0])).clamp(0., 1.)
            } else {
                0.
            };
            row[target] =
                (a[1] + (b[1] - a[1]) * crate::timeline::ease(&entry["curve"], u)?) as f32;
        }
    }
    if !morph.is_empty() {
        applied.push(st("morph_keys"))
    }
    let output = Path::new(j["output"].s()?);
    if (auto || bake_keys) && output.exists() {
        return fail(&format!(
            "output already exists: {}; choose a new output path",
            output.display()
        ));
    }
    if bake_keys && output.with_extension("reach_keys.json").exists() {
        return fail(&format!(
            "sidecar already exists: {}; choose a new output path",
            output.with_extension("reach_keys.json").display()
        ));
    }
    let mut spec = j["reach_ik"].clone();
    let mut corrections = Vec::new();
    let total_start = std::time::Instant::now();
    let mut temporary = TempAttempts(Vec::new());
    let mut step = 0usize;
    let (reach, reach_ms, physics_baked, before, after, gate, winner_poses, winner_path) = loop {
        let attempt_start = std::time::Instant::now();
        poses = base.clone();
        let reach_t0 = std::time::Instant::now();
        let reach = crate::reach::apply_reach(m, &mut poses, &spec, unit_cm)?;
        let reach_ms = reach_t0.elapsed().as_secs_f64() * 1e3;
        let mut physics_baked = None;
        let mut phys_warnings = Vec::new();
        if j["bake_physics"] != J::Null {
            let (report, ws) = crate::physics::bake_clip(m, &mut poses, fps, &j["bake_physics"])?;
            physics_baked = Some(report);
            phys_warnings = ws;
        }
        let path = if auto {
            let stem = output
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or("invalid output filename")?;
            let path =
                output.with_file_name(format!(".{stem}.{}.auto{step}.glb", std::process::id()));
            if path.exists() {
                return fail("auto correction temporary output already exists");
            }
            path
        } else {
            output.to_path_buf()
        };
        let (before, after) = export_animation(
            m,
            j["clip"].s()?,
            fps,
            &poses,
            j["interpolation"].s().ok() == Some("bezier"),
            &path,
            AnimationOptions {
                keep_static_bones: j["keep_static_bones"] == J::Bool(true),
                qa: (qa != J::Null).then_some(&qa),
                events: (events != J::Null).then_some(&events),
                tolerance,
                source: src_anim,
                morph: morph.clone(),
            },
        )?;
        if auto {
            temporary.0.push(path.clone());
        }
        let gate = if j["verify_with_gate"] == J::Bool(true) {
            let mut gate_job = j.clone();
            gate_job["output"] = st(path.to_str().ok_or("invalid output path")?);
            verify_gate(
                &gate_job,
                fps,
                reach.as_ref().map_or_else(Vec::new, |r| r.checks.clone()),
            )?
        } else {
            J::Null
        };
        if step > 0 {
            let mut entries = Vec::new();
            for entry in spec.list()? {
                let id = entry["id"].s().unwrap_or("");
                if entry["mode"].s().unwrap_or("hand_to_prop") == "hand_to_prop"
                    && (entry["prop"] != J::Null || entry["prop_socket"] != J::Null)
                {
                    entries.push(obj([
                        ("id", st(id)),
                        (
                            "palm_clearance_cm",
                            J::Num(entry["palm_clearance_cm"].opt_f(0.)?),
                        ),
                        (
                            "elbow_swivel_deg",
                            J::Num(entry["elbow_swivel_deg"].opt_f(0.)?),
                        ),
                    ]));
                }
            }
            corrections.push(obj([
                ("step", num(step)),
                ("entries", arr(entries)),
                ("gate_status", gate["status"].clone()),
                ("ms", J::Num(attempt_start.elapsed().as_secs_f64() * 1e3)),
            ]));
        }
        let passed = gate["status"].s().ok() == Some("PASS");
        let retry =
            auto && !passed && step < 3 && patch_reach(&mut spec, &j["reach_ik"], &gate, step + 1)?;
        if !retry {
            if auto && !passed {
                let why = if step < 3 {
                    "no palm_clearance_cm or elbow_swivel_deg step applies to its failures"
                } else {
                    "the 3 correction steps ran out"
                };
                warnings.push(st(&format!(
                    "auto_apply_safe: the gate is still {} after {step} correction step(s): {why}; see gate.failures and suggested_patches",
                    gate["status"].s().unwrap_or("not PASS")
                )));
            }
            if reach.is_some() {
                applied.push(st("reach_ik"));
            }
            if let Some(r) = &reach {
                warnings.extend(r.warnings.iter().cloned());
            }
            if reach.is_some() && j["compress_tol_deg"] != J::Null {
                warnings.push(st(
                    "compress_tol_deg is lossy: reach_ik contact accuracy is no longer exact",
                ));
            }
            if physics_baked.is_some() {
                applied.push(st("bake_physics"));
                warnings.extend(phys_warnings.iter().map(|w| st(w)));
            }
            break (
                reach,
                reach_ms,
                physics_baked,
                before,
                after,
                gate,
                poses.clone(),
                path,
            );
        }
        step += 1;
    };
    let total_ms = total_start.elapsed().as_secs_f64() * 1e3;
    if auto {
        crate::system::publish(&winner_path, output)?;
    }
    let mut res = obj([
        ("frames", num(n)),
        ("fps", J::Num(fps)),
        ("keyframes_before", num(before)),
        ("keyframes_after", num(after)),
        ("warnings", arr(warnings)),
        ("applied_edits", arr(applied)),
        ("total_ms", J::Num(total_ms)),
    ]);
    if let Some(pb) = physics_baked {
        res["physics_baked"] = pb;
    }
    if let Some(s6) = solve_6dof_report {
        res["solve_6dof_report"] = s6;
    }
    if let Some(r) = ik_report {
        res["ik_report"] = r;
    }
    if !keypose_ik_report.is_empty() {
        res["keypose_ik_report"] = arr(keypose_ik_report);
    }
    if let Some(r) = reach {
        if bake_keys {
            res["baked_keys"] = write_reach_keys(m, &winner_poses, &r, output, &j["clip"], fps, n)?;
        }
        res["reach_report"] = r.report;
        res["reach_solve_ms"] = J::Num(reach_ms);
    }
    if auto {
        res["auto_corrections"] = arr(corrections);
    }
    if gate != J::Null {
        let mut patches = Vec::new();
        for f in gate["failures"].list()? {
            let metric = f["metric"].s().unwrap_or("");
            let delta = match metric {
                "grip_penetration_cm" => f["fix"]["palm_clearance_cm_delta"].f().ok(),
                "mesh_penetration_cm" => f["max_val"].f().ok().map(|v| v + 0.3),
                _ => None,
            };
            if let Some(delta) = delta {
                let mut patch = obj([
                    ("op", st("clip-edit")),
                    ("issue", st(metric)),
                    ("palm_clearance_cm_delta", J::Num(delta)),
                    ("reason", st("advisory, scene untouched")),
                ]);
                if let Ok(target) = f["target"].s() {
                    if j["reach_ik"].list()?.iter().enumerate().any(|(i, e)| {
                        e["id"]
                            .s()
                            .map_or_else(|_| format!("reach_{i}"), str::to_owned)
                            == target
                    }) {
                        patch["reach_id"] = st(target);
                    }
                }
                patches.push(patch);
            }
        }
        if !patches.is_empty() {
            res["suggested_patches"] = arr(patches);
        }
        res["gate"] = gate;
    }
    Ok(res)
}

fn write_reach_keys(
    m: &Model,
    poses: &[Vec<Tr>],
    reach: &crate::reach::ReachOut,
    output: &Path,
    clip: &J,
    fps: f64,
    n: usize,
) -> R<J> {
    let mut nodes = std::collections::BTreeMap::new();
    let (mut lo, mut hi) = (usize::MAX, 0usize);
    for (&node, &(a, b)) in &reach.spans {
        lo = lo.min(a);
        hi = hi.max(b);
        nodes.insert(
            m.names[node].clone(),
            obj([
                ("frames", arr([num(a), num(b)])),
                (
                    "translation",
                    arr((a..=b).map(|f| nums(poses[f][node].t.a()))),
                ),
                ("rotation", arr((a..=b).map(|f| nums(poses[f][node].q.a())))),
                ("scale", arr((a..=b).map(|f| nums(poses[f][node].s.a())))),
            ]),
        );
    }
    let path = output.with_extension("reach_keys.json");
    let data = obj([
        ("clip", clip.clone()),
        ("fps", J::Num(fps)),
        ("frames", num(n)),
        ("entries", arr(reach.baked_entries.clone())),
        ("nodes", J::Obj(nodes)),
    ]);
    crate::batch::save(&path, &data)?;
    Ok(obj([
        ("path", st(path.to_str().ok_or("invalid sidecar path")?)),
        ("nodes", num(reach.spans.len())),
        ("frames", arr([num(lo), num(hi)])),
    ]))
}

/// One `auto_apply_safe` micro step on the `reach_ik` spec; false when no entry could be patched.
fn patch_reach(spec: &mut J, original: &J, gate: &J, step: usize) -> R<bool> {
    let failures = gate["failures"].list()?;
    let mesh = failures
        .iter()
        .find(|f| f["metric"].s().ok() == Some("mesh_penetration_cm"))
        .and_then(|f| f["max_val"].f().ok())
        .map(|v| v + 0.3);
    let mut patched = false;
    if let J::Arr(entries) = spec {
        for (i, entry) in entries.iter_mut().enumerate() {
            if entry["mode"].s().unwrap_or("hand_to_prop") != "hand_to_prop"
                || (entry["prop"] == J::Null && entry["prop_socket"] == J::Null)
            {
                continue;
            }
            let id = entry["id"]
                .s()
                .map_or_else(|_| format!("reach_{i}"), str::to_owned);
            let grip = failures
                .iter()
                .find(|f| {
                    f["metric"].s().ok() == Some("grip_penetration_cm")
                        && f["target"].s().ok() == Some(id.as_str())
                })
                .and_then(|f| f["fix"]["palm_clearance_cm_delta"].f().ok());
            let Some(delta) = grip.or(mesh) else { continue };
            entry["palm_clearance_cm"] =
                J::Num((entry["palm_clearance_cm"].opt_f(0.)? + delta.clamp(0.2, 1.5)).min(20.));
            if step >= 2 {
                let base = original.items()?[i]["elbow_swivel_deg"].opt_f(0.)?;
                entry["elbow_swivel_deg"] =
                    J::Num((base + if step == 2 { 5. } else { -5. }).clamp(-180., 180.));
            }
            patched = true;
        }
    }
    Ok(patched)
}

struct TempAttempts(Vec<std::path::PathBuf>);
impl Drop for TempAttempts {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Stage 2 numeric gate on the written clip: bone length, mesh overlap and the auto grip checks.
fn verify_gate(j: &J, fps: f64, checks: Vec<J>) -> R<J> {
    let out = Model::load(Path::new(j["output"].s()?))?;
    let mut q = obj([
        ("clip", j["clip"].clone()),
        ("fps", J::Num(fps)),
        ("output_mode", st("gate")),
        ("max_issues", num(32)),
    ]);
    if !checks.is_empty() {
        q["grip_checks"] = arr(checks);
    }
    for k in ["config", "thresholds"] {
        if j[k] != J::Null {
            q[k] = j[k].clone();
        }
    }
    let mut g = crate::quality::score(&out, &q)?;
    // shortcut: drops metrics reach does not own (jitter, foot slide of the source clip) but keeps the
    // overall status of kept issues, so a WARN-level kept issue may read FAIL; upgrade when gate
    // issues carry their own severity.
    let owned: Vec<J> = g["failures"]
        .list()?
        .iter()
        .filter(|f| {
            f["metric"].s().is_ok_and(|s| {
                s.starts_with("grip_")
                    || s == "bone_length_change_pct"
                    || s == "mesh_penetration_cm"
            })
        })
        .take(crate::gate::max_issues(j))
        .cloned()
        .collect();
    if let J::Obj(o) = &mut g {
        o.remove("omitted_count");
        if owned.is_empty() {
            o.remove("failures");
            o.insert("status".into(), st("PASS"));
        } else {
            o.insert("failures".into(), arr(owned));
        }
    }
    Ok(g)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn curve_reduction_and_loop_endpoints() {
        let mut keys = [[0.; 4]; 5];
        for (i, k) in keys.iter_mut().enumerate() {
            k[0] = i as f64;
        }
        for cubic in [false, true] {
            assert_eq!(reduce(&keys, "translation", cubic, 0.), [0, 4]);
        }
        keys[2][1] = 3.;
        assert!(reduce(&keys, "translation", false, 0.01).contains(&2));
        let a = Tr::default();
        let b = Tr {
            t: V(4., 0., 0.),
            ..a
        };
        for (u, x) in [(-1., 0.), (0., 0.), (0.5, 2.), (1., 4.), (2., 4.)] {
            assert_eq!(blend(a, b, smoothstep(u)).t.0, x);
        }
    }
}
