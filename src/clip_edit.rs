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

/// Piecewise-linear `retime` map: `[source_frame, output_frame]` pairs, both strictly increasing.
struct Retime(Vec<[f64; 2]>);
impl Retime {
    fn parse(spec: &J, n: usize) -> R<Self> {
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
        Ok(Self(keys))
    }
    /// The last output frame.
    fn last_out(&self) -> f64 {
        self.0[self.0.len() - 1][1].round()
    }
    /// Source frame shown at output frame `of` (held before the first and after the last pair).
    fn src(&self, of: f64) -> f64 {
        let keys = &self.0;
        let last = keys[keys.len() - 1];
        if of <= keys[0][1] {
            keys[0][0]
        } else if of >= last[1] {
            last[0]
        } else {
            let idx = keys
                .partition_point(|k| k[1] <= of)
                .clamp(1, keys.len() - 1);
            let (a, b) = (keys[idx - 1], keys[idx]);
            let u = ((of - a[1]) / (b[1] - a[1]).max(1e-9)).clamp(0.0, 1.0);
            a[0] + (b[0] - a[0]) * u
        }
    }
    /// First (fractional) output frame showing source frame `p`: 0 up to the first pair, infinite
    /// past the last one (that part of the source is cut).
    fn out(&self, p: f64) -> f64 {
        let keys = &self.0;
        if p <= keys[0][0] {
            0.
        } else if p > keys[keys.len() - 1][0] {
            f64::INFINITY
        } else {
            let idx = keys.partition_point(|k| k[0] < p).clamp(1, keys.len() - 1);
            let (a, b) = (keys[idx - 1], keys[idx]);
            a[1] + (b[1] - a[1]) * (p - a[0]) / (b[0] - a[0])
        }
    }
}

/// Resample the pose sequence through the retime map.
fn retime_poses(m: &Model, poses: &[Vec<Tr>], r: &Retime) -> Vec<Vec<Tr>> {
    let n = poses.len();
    let new_n = r.last_out() as usize + 1;
    let mut out = Vec::with_capacity(new_n);
    for f in 0..new_n {
        let src_f = r.src(f as f64);
        let lo = (src_f.floor() as usize).min(n - 1);
        let hi = (lo + 1).min(n - 1);
        let u = (src_f - lo as f64).clamp(0.0, 1.0);
        let mut frame = Vec::with_capacity(m.rest.len());
        for j in 0..m.rest.len() {
            frame.push(blend(poses[lo][j], poses[hi][j], u));
        }
        out.push(frame);
    }
    out
}

/// Apply Gaussian quaternion smoothing over targeted frame spans and bones while protecting impact frames.
fn apply_smooth_spans(m: &Model, poses: &mut [Vec<Tr>], spans: &J) -> R<()> {
    use std::collections::BTreeSet;
    let n = poses.len();
    for sp in spans.list()? {
        let (from, to) = range(sp, n)?;
        let sigma = sp["sigma"].opt_f(1.4)?;
        if sigma <= 0. {
            return fail(&format!("smooth_spans sigma {sigma} must be > 0"));
        }
        let margin = sp["hit_protect_margin"].opt_u(1)?;
        let mut protected = BTreeSet::new();
        for hf in sp["hit_protect_frames"].list()? {
            let f = hf.u()?;
            if f < n {
                for k in f.saturating_sub(margin)..=f.saturating_add(margin).min(n - 1) {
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
                for k in i.saturating_sub(radius)..=i.saturating_add(radius).min(n - 1) {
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
    retimed_metadata(
        src["extras"]["formframe_events"].clone(),
        clip.qa.clone(),
        n,
        fps,
        None,
    )
}

/// Base clip events and QA frames moved onto the `n` output frames at `fps`: rescaled from the
/// source fps, then through the retime map when there is one.
fn retimed_metadata(
    mut events: J,
    mut qa: J,
    n: usize,
    fps: f64,
    retime: Option<&Retime>,
) -> R<(J, J)> {
    // Source frame position `p` (in output-fps frames) -> output frame position, and back.
    let out = |p: f64| retime.map_or(p, |r| r.out(p));
    let back = |k: usize| retime.map_or(k as f64, |r| r.src(k as f64));
    if let J::Obj(_) = &events {
        let old = rate(&events["fps"], fps)?;
        let frame = |i: usize| num((out(i as f64 * fps / old).round() as usize).min(n - 1));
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
                        |f: usize| (out((f as f64 - 0.5) * fps / old).ceil() as usize).min(n);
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
        && (old != fps || retime.is_some())
    {
        for k in ["hit_frame", "tell_frames"] {
            if let Ok(i) = qa[k].u() {
                qa[k] = num((out(i as f64 * fps / old).round() as usize).min(n - 1));
            }
        }
        if let J::Arr(feet) = &mut qa["feet"] {
            for foot in feet {
                for k in ["contacts", "contact_ids"] {
                    if let J::Arr(values) = &foot[k]
                        && !values.is_empty()
                    {
                        foot[k] = arr((0..n).map(|i| {
                            values[((back(i) * old / fps).round() as usize).min(values.len() - 1)]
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

/// Poses for frames 0..=last of every bone fit the job's working-memory budget: the base clip, the
/// attempt being solved and its export copy, plus the best attempt kept under auto_apply_safe. Sizes
/// within the old fixed cap (last frame <= MAX_FRAMES, frames x bones <= 1e6) always run.
pub(crate) fn pose_budget(last: f64, m: &Model, j: &J) -> R<()> {
    let bones = m.rest.len();
    if last <= crate::validate::MAX_FRAMES as f64 && (last + 1.) * bones as f64 <= 1e6 {
        return Ok(());
    }
    let copies = 3 + usize::from(j["auto_apply_safe"] == J::Bool(true));
    crate::dynamics::check_track_size(
        "clip-edit poses",
        last + 1.,
        copies * bones * std::mem::size_of::<Tr>(),
        "shorten the clip or lower fps",
    )
}
pub fn edit(m: &Model, j: &J) -> R<J> {
    if m.rest.is_empty() {
        return fail("clip-edit needs at least one node");
    }
    let has_source = j["source_clip"] != J::Null;
    let has_keyposes = j["keyposes"] != J::Null;
    let has_6dof = j["solve_6dof"] != J::Null;
    let has_loco = j["locomotion"] != J::Null;
    if !has_source && !has_keyposes && !has_6dof && !has_loco {
        return fail("clip-edit requires source_clip, keyposes, solve_6dof, or locomotion");
    }
    if has_loco
        && let Some(other) = ["keyposes", "source_clip", "solve_6dof"]
            .into_iter()
            .find(|k| j[*k] != J::Null)
    {
        return fail(&format!(
            "locomotion and {other}: one base-pose source; put attack keys in locomotion.moves[].keyposes"
        ));
    }
    crate::reach::report_ignored(&j["reach_ik"])?;
    let config = crate::input_doc(j, "config")?;
    let mpu = config["meters_per_unit"].opt_f(1.)?;
    let resolve_body = || crate::body::Body::resolve(m, &j["rig_roles"], "rig_roles");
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
    let source_fps = src_clip.as_ref().and_then(|clip| clip.source_fps());
    let fps = rate(&j["fps"], source_fps.unwrap_or(30.))?;

    let mut applied = vec![];
    let mut warnings = vec![];
    let mut keypose_ik_report = vec![];
    let mut keypose_facing = None;
    let (mut loco_events, mut loco_report) = (J::Null, None);
    let mut stage_ms = std::collections::BTreeMap::new();
    let t = std::time::Instant::now();
    let mut poses = if has_loco {
        if mpu <= 0. {
            return fail(&format!(
                "config.meters_per_unit {mpu}: locomotion needs a positive value"
            ));
        }
        let body = resolve_body()?;
        let built = crate::locomotion::build(m, &j["locomotion"], &body, fps, 9.81 / mpu, &[])?;
        for (field, got, used, why) in built.adjusted {
            crate::system::adjusted(&field, got, used, why);
        }
        let mut poses = built.poses;
        let mut last = (poses.len() - 1).max(max_morph_f);
        if let Ok(req_n) = j["frames"].u() {
            last = last.max(req_n.saturating_sub(1));
        }
        pose_budget(last as f64, m, j)?;
        let hold = poses[poses.len() - 1].clone();
        poses.resize(last + 1, hold);
        applied.push(st("locomotion"));
        (loco_events, loco_report) = (built.events, Some(built.report));
        poses
    } else if has_keyposes {
        let base_poses = if let Some(ref clip) = src_clip {
            let mut last = (clip.duration * fps).round().max(max_morph_f as f64);
            if let Ok(req_n) = j["frames"].u() {
                last = last.max(req_n.saturating_sub(1) as f64);
            }
            pose_budget(last, m, j)?;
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
        let (syn, sn, ik_rows) = crate::pose_synth::synthesize(m, base_poses.as_deref(), j, fps)?;
        keypose_ik_report = ik_rows;
        if max_morph_f >= sn {
            return fail("morph_keys exceed synthesized keyposes frame range");
        }
        applied.push(st("keyposes"));
        keypose_facing = facing(m, &resolve_body()?, &j["keyposes"], &syn)?;
        syn
    } else if has_source {
        let clip = src_clip.as_ref().unwrap();
        let mut last = (clip.duration * fps).round().max(max_morph_f as f64);
        if let Ok(req_n) = j["frames"].u() {
            last = last.max(req_n.saturating_sub(1) as f64);
        }
        pose_budget(last, m, j)?;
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
        pose_budget(last, m, j)?;
        let n = (last as usize).max(1) + 1;
        vec![m.rest.clone(); n]
    };
    let stage = if has_loco {
        "locomotion"
    } else if has_keyposes {
        "keyposes"
    } else {
        "source"
    };
    lap(&mut stage_ms, stage, t);
    let retime = if j["retime"] != J::Null {
        let t = std::time::Instant::now();
        let r = Retime::parse(&j["retime"], poses.len())?;
        pose_budget(r.last_out(), m, j)?;
        poses = retime_poses(m, &poses, &r);
        applied.push(st("retime"));
        lap(&mut stage_ms, "retime", t);
        Some(r)
    } else {
        None
    };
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
        pose_budget(total as f64 - 1., m, j)?;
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
    let mut look_at = None;
    if j["breathing"] != J::Null || j["idle_sway"] != J::Null || j["look_at"] != J::Null {
        let body = resolve_body()?;
        if crate::micro_motion::apply_breathing(m, &body, &mut poses, fps, &j["breathing"])? {
            applied.push(st("breathing"));
        }
        if crate::micro_motion::apply_idle_sway(m, &body, &mut poses, fps, &j["idle_sway"])? {
            applied.push(st("idle_sway"));
        }
        if j["look_at"] != J::Null {
            look_at = Some(crate::micro_motion::look_at(
                m,
                &body,
                &mut poses,
                fps,
                &j["look_at"],
            )?);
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
            crate::shot_beats::root_bone(&resolve_body()?).unwrap_or(0)
        };
        let compose_mode = spec["mode"].s().unwrap_or("replace");
        if !matches!(compose_mode, "replace" | "compose") {
            return fail("solve_6dof.mode must be 'replace' or 'compose'");
        }
        let dur = (n.saturating_sub(1) as f64) / fps - spec["t0"].opt_f(0.0)?;
        let t = std::time::Instant::now();
        let traj = crate::dynamics::solver6dof::solve(spec, fps, dur)?;
        lap(&mut stage_ms, "solve_6dof", t);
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
    let (base_events, base_qa) = match (&src_clip, src_anim) {
        (Some(clip), Some(src)) => (src["extras"]["formframe_events"].clone(), clip.qa.clone()),
        _ => (loco_events, J::Null),
    };
    let (mut events, mut qa) = retimed_metadata(base_events, base_qa, n, fps, retime.as_ref())?;
    // a clip without events of its own (keyposes, 6dof) carries the config's hit and tell frames
    if events == J::Null {
        let mut made = obj([
            ("fps", J::Num(fps)),
            ("duration_s", J::Num((n - 1) as f64 / fps)),
        ]);
        for (key, to) in [
            ("hit_frame", "hit_frame"),
            ("tell_frames", "tell_end_frame"),
        ] {
            let Ok(f) = config[key].u() else {
                continue;
            };
            if f >= n {
                crate::system::adjusted(&format!("config.{key}"), num(f), J::Null, "outside_clip");
                continue;
            }
            made[to] = num(f);
            if key == "hit_frame" {
                made["hit_s"] = J::Num(f as f64 / fps);
            }
        }
        if made["hit_frame"] != J::Null || made["tell_end_frame"] != J::Null {
            events = made;
        }
    }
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
    let t = std::time::Instant::now();
    let ik_report = crate::reach::apply_ik_targets(m, &mut poses, &j["ik_targets"])?;
    if ik_report.is_some() {
        applied.push(st("ik_targets"));
        lap(&mut stage_ms, "ik_targets", t);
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
    let unit_cm = 100. * mpu;
    let auto = j["auto_apply_safe"] == J::Bool(true);
    let bake_keys = j["bake_to_clip"] == J::Bool(true);
    if auto && j["verify_with_gate"] != J::Bool(true) {
        return fail("auto_apply_safe requires verify_with_gate");
    }
    if bake_keys && j["reach_ik"].list()?.is_empty() {
        return fail("bake_to_clip requires non-empty reach_ik");
    }
    let base = poses;
    let tolerance = if j["compress_tol_deg"] != J::Null {
        let deg = j["compress_tol_deg"].f()?;
        let meters = j["compress_tol_m"].opt_f(0.001)?;
        let units = config["meters_per_unit"].opt_f(qa["meters_per_unit"].opt_f(1.)?)?;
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
        crate::dynamics::check_track_size(
            "clip-edit morph_keys",
            n as f64,
            width * std::mem::size_of::<f32>(),
            "key fewer morph targets or shorten the clip",
        )?;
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
    let total_start = std::time::Instant::now();
    let mut temporary = TempAttempts(Vec::new());
    let mut attempt = |spec: &J, step: usize| -> R<Attempt> {
        let mut poses = base.clone();
        let reach_t0 = std::time::Instant::now();
        let reach = crate::reach::apply_reach(m, &mut poses, spec, unit_cm)?;
        let reach_ms = reach_t0.elapsed().as_secs_f64() * 1e3;
        if reach.is_some() {
            lap(&mut stage_ms, "reach_ik", reach_t0);
        }
        let physics = if j["bake_physics"] != J::Null {
            let t = std::time::Instant::now();
            let baked = crate::physics::bake_clip(m, &mut poses, fps, &j["bake_physics"])?;
            lap(&mut stage_ms, "bake_physics", t);
            Some(baked)
        } else {
            None
        };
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
        let t = std::time::Instant::now();
        let keys = export_animation(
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
        lap(&mut stage_ms, "export", t);
        if auto {
            temporary.0.push(path.clone());
        }
        let (gate, rank) = if j["verify_with_gate"] == J::Bool(true) {
            let t = std::time::Instant::now();
            let mut gate_job = j.clone();
            gate_job["output"] = st(path.to_str().ok_or("invalid output path")?);
            let gate = verify_gate(
                &gate_job,
                fps,
                reach.as_ref().map_or_else(Vec::new, |r| r.checks.clone()),
            )?;
            lap(&mut stage_ms, "gate", t);
            gate
        } else {
            (J::Null, Default::default())
        };
        Ok(Attempt {
            spec: spec.clone(),
            reach,
            reach_ms,
            physics,
            keys,
            gate,
            rank,
            poses,
            path,
        })
    };
    let mut spec = j["reach_ik"].clone();
    // Only the best attempt so far and the one being made stay in memory.
    let mut best = attempt(&spec, 0)?;
    let mut best_step = 0;
    let mut corrections = Vec::new();
    let mut rejected = Vec::new();
    let stop = if auto {
        // the latest attempt's gate: the next step patches from it
        let mut gate = best.gate.clone();
        let mut step = 0;
        loop {
            if gate["status"].s().ok() == Some("PASS") {
                break "pass";
            }
            step += 1;
            if step > 3 {
                break "step_limit";
            }
            let patches = reach_patches(
                m,
                &spec,
                &j["reach_ik"],
                &gate,
                step,
                n,
                unit_cm,
                &mut rejected,
            )?;
            if patches.is_empty() {
                break "no_patch";
            }
            let entries = spec.items()?;
            let mut row = obj([
                ("step", num(step)),
                (
                    "changes",
                    arr(patches.iter().map(|p| {
                        obj([
                            ("path", st(&format!("reach_ik.{}.{}", p.entry, p.field))),
                            ("from", entries[p.entry][p.field].clone()),
                            ("to", J::Num(p.to)),
                            ("issue", st(p.issue)),
                        ])
                    })),
                ),
            ]);
            // a later step starts from the previous step's `after`
            if step == 1 {
                row["before"] = measured(&gate)?;
            }
            if let J::Arr(entries) = &mut spec {
                for p in &patches {
                    entries[p.entry][p.field] = J::Num(p.to);
                }
            }
            let t0 = std::time::Instant::now();
            match attempt(&spec, step) {
                Ok(a) => {
                    let mut entries = Vec::new();
                    for entry in spec.list()? {
                        if entry["mode"].s().unwrap_or("hand_to_prop") == "hand_to_prop"
                            && (entry["prop"] != J::Null || entry["prop_socket"] != J::Null)
                        {
                            entries.push(obj([
                                ("id", st(entry["id"].s().unwrap_or(""))),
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
                    row["entries"] = arr(entries);
                    row["gate_status"] = a.gate["status"].clone();
                    row["ms"] = J::Num(t0.elapsed().as_secs_f64() * 1e3);
                    row["after"] = measured(&a.gate)?;
                    corrections.push(row);
                    gate = a.gate.clone();
                    // a tie keeps the earlier attempt
                    let (x, y) = (a.rank, best.rank);
                    if x.0
                        .cmp(&y.0)
                        .then(x.1.cmp(&y.1))
                        .then(x.2.total_cmp(&y.2))
                        .is_lt()
                    {
                        best = a;
                        best_step = step;
                    }
                }
                // A later attempt never fails the job: the best attempt so far is returned.
                Err(e) => {
                    row["error"] = st(&e.to_string());
                    corrections.push(row);
                    break "attempt_failed";
                }
            }
        }
    } else {
        ""
    };
    // the published request's own attempt: its failures are the reply's gate.failures
    if best_step == 0
        && let Some(J::Obj(first)) = corrections.first_mut()
    {
        first.remove("before");
    }
    let Attempt {
        spec: used_spec,
        reach,
        reach_ms,
        physics,
        keys: (before, after),
        gate,
        poses: winner_poses,
        path: winner_path,
        ..
    } = best;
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
    if let Some((_, ws)) = &physics {
        applied.push(st("bake_physics"));
        warnings.extend(ws.iter().map(|w| st(w)));
    }
    let total_ms = total_start.elapsed().as_secs_f64() * 1e3;
    if auto {
        crate::system::publish(&winner_path, output)?;
        for (i, (got, used)) in j["reach_ik"]
            .list()?
            .iter()
            .zip(used_spec.list()?)
            .enumerate()
        {
            for field in ["palm_clearance_cm", "elbow_swivel_deg"] {
                if got[field] != used[field] {
                    crate::system::adjusted(
                        &format!("reach_ik.{i}.{field}"),
                        got[field].clone(),
                        used[field].clone(),
                        "auto_apply_safe",
                    );
                }
            }
        }
    }
    let mut res = obj([
        ("frames", num(n)),
        ("fps", J::Num(fps)),
        ("source_fps", source_fps.map_or(J::Null, J::Num)),
        (
            "source_fps_inferred",
            J::Bool(src_clip.as_ref().is_some_and(|clip| clip.fps_is_inferred())),
        ),
        ("output_fps", J::Num(fps)),
        ("keyframes_before", num(before)),
        ("keyframes_after", num(after)),
        ("warnings", arr(warnings)),
        ("applied_edits", arr(applied)),
        ("total_ms", J::Num(total_ms)),
        (
            "stage_ms",
            J::Obj(
                stage_ms
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), J::Num(v)))
                    .collect(),
            ),
        ),
    ]);
    if let Some((pb, _)) = physics {
        res["physics_baked"] = pb;
    }
    if let Some(s6) = solve_6dof_report {
        res["solve_6dof_report"] = s6;
    }
    if let Some(r) = ik_report {
        res["ik_report"] = r;
    }
    if !keypose_ik_report.is_empty() {
        res["keypose_ik_report"] = keypose_misses(keypose_ik_report);
    }
    if let Some(f) = keypose_facing {
        res["keypose_facing"] = f;
    }
    if let Some(r) = look_at {
        res["look_at"] = r;
    }
    if let Some(r) = loco_report {
        res["locomotion"] = r;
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
        res["auto_best_step"] = num(best_step);
        res["auto_stop"] = st(stop);
        if !rejected.is_empty() {
            res["auto_rejected_patches"] = arr(rejected.into_iter().map(|(_, row)| row));
        }
    }
    if gate != J::Null {
        // The palm_clearance_cm the next auto_apply_safe step would set, as clip-edit request paths.
        let patches = reach_patches(
            m,
            &used_spec,
            &j["reach_ik"],
            &gate,
            1,
            n,
            unit_cm,
            &mut vec![],
        )?;
        if !patches.is_empty() {
            res["suggested_patches"] = arr(patches.iter().map(|p| {
                obj([
                    ("op", st("clip-edit")),
                    ("issue", st(p.issue)),
                    ("path", st(&format!("reach_ik.{}.{}", p.entry, p.field))),
                    ("value", J::Num(p.to)),
                ])
            }));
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

/// One reach_ik solve, physics bake and export (+ gate) of the clip; `auto_apply_safe` keeps the
/// best attempt and publishes it.
struct Attempt {
    spec: J,
    reach: Option<crate::reach::ReachOut>,
    reach_ms: f64,
    physics: Option<(J, Vec<String>)>,
    keys: (usize, usize),
    gate: J,
    rank: Rank,
    poses: Vec<Vec<Tr>>,
    path: std::path::PathBuf,
}

/// One `reach_ik` field an `auto_apply_safe` step (or a suggested patch) sets.
struct Patch {
    entry: usize,
    field: &'static str,
    to: f64,
    issue: &'static str,
}

/// `auto_apply_safe` step `step` (1..=3) from the gate of the clip `spec` made, per hand_to_prop
/// prop / prop_socket entry: palm_clearance_cm += its grip penetration, else the deepest mesh
/// penetration + 0.3 cm, by 0.2..1.5 cm; from step 2 also elbow_swivel_deg = the request value +5
/// (step 2) or -5 (step 3). An entry whose patched form does not parse stays unpatched, is listed
/// in `rejected` (entry index, row) and skipped by later steps.
#[allow(clippy::too_many_arguments)]
fn reach_patches(
    m: &Model,
    spec: &J,
    original: &J,
    gate: &J,
    step: usize,
    n: usize,
    unit_cm: f64,
    rejected: &mut Vec<(usize, J)>,
) -> R<Vec<Patch>> {
    let failures = gate["failures"].list()?;
    let max_val = |metric: &str, target: Option<&str>| {
        failures
            .iter()
            .find(|f| {
                f["metric"].s().ok() == Some(metric)
                    && target.is_none_or(|t| f["target"].s().ok() == Some(t))
            })
            .and_then(|f| f["max_val"].f().ok())
    };
    let mesh = max_val("mesh_penetration_cm", None).map(|v| v + 0.3);
    let mut out = vec![];
    for (i, entry) in spec.list()?.iter().enumerate() {
        if entry["mode"].s().unwrap_or("hand_to_prop") != "hand_to_prop"
            || (entry["prop"] == J::Null && entry["prop_socket"] == J::Null)
            || rejected.iter().any(|(e, _)| *e == i)
        {
            continue;
        }
        let id = entry["id"]
            .s()
            .map_or_else(|_| format!("reach_{i}"), str::to_owned);
        let (issue, delta) = match (max_val("grip_penetration_cm", Some(id.as_str())), mesh) {
            (Some(d), _) => ("grip_penetration_cm", d),
            (None, Some(d)) => ("mesh_penetration_cm", d),
            (None, None) => continue,
        };
        let mut fields = vec![(
            "palm_clearance_cm",
            entry["palm_clearance_cm"].opt_f(0.)? + delta.clamp(0.2, 1.5),
        )];
        if step >= 2 {
            let base = original.items()?[i]["elbow_swivel_deg"].opt_f(0.)?;
            fields.push((
                "elbow_swivel_deg",
                (base + if step == 2 { 5. } else { -5. }).clamp(-180., 180.),
            ));
        }
        let mut patched = entry.clone();
        for &(field, to) in &fields {
            patched[field] = J::Num(to);
        }
        match crate::reach::check_entry(m, &patched, n, unit_cm) {
            Ok(()) => out.extend(fields.into_iter().map(|(field, to)| Patch {
                entry: i,
                field,
                to,
                issue,
            })),
            Err(e) => rejected.extend(fields.into_iter().map(|(field, to)| {
                let row = obj([
                    ("step", num(step)),
                    ("path", st(&format!("reach_ik.{i}.{field}"))),
                    ("value", J::Num(to)),
                    ("error", st(&e.to_string())),
                ]);
                (i, row)
            })),
        }
    }
    Ok(out)
}

/// Adds the milliseconds since `since` to `stage` of the result's `stage_ms`.
fn lap(
    stages: &mut std::collections::BTreeMap<&'static str, f64>,
    stage: &'static str,
    since: std::time::Instant,
) {
    *stages.entry(stage).or_default() += since.elapsed().as_secs_f64() * 1e3;
}

/// A table as `{cols, rows}`: the column names once, one array per row.
fn columns(cols: &[&str], rows: impl IntoIterator<Item = J>) -> J {
    obj([
        ("cols", arr(cols.iter().map(|c| st(c)))),
        ("rows", arr(rows)),
    ])
}

/// `keyposes[].ik` rows (one per goal): the count of goals reached on every judged frame, and a
/// row only for each goal clamped out of reach.
fn keypose_misses(rows: Vec<J>) -> J {
    const COLS: [&str; 5] = [
        "keypose",
        "frame",
        "bones",
        "unreachable_deficit_m",
        "unreachable_frames",
    ];
    let (reached, missed): (Vec<J>, Vec<J>) = rows
        .into_iter()
        .partition(|r| r["target_reached"] == J::Bool(true));
    let mut out = columns(
        &COLS,
        missed.iter().map(|r| arr(COLS.map(|c| r[c].clone()))),
    );
    out["reached"] = num(reached.len());
    out
}

/// Model-space yaw (degrees about +Y, 0 = +Z, positive toward +X) of the body's rest front carried
/// by the root (as keyposes.root_rot_deg turns it) and the head, at each keypose that sets
/// root_rot_deg, torso_tilt_deg, bone_rot_deg or turn_deg; None when none does.
fn facing(m: &Model, body: &crate::body::Body, keyposes: &J, poses: &[Vec<Tr>]) -> R<Option<J>> {
    let mut keys = vec![];
    for (k, key) in keyposes.list()?.iter().enumerate() {
        if ["root_rot_deg", "torso_tilt_deg", "bone_rot_deg", "turn_deg"]
            .iter()
            .any(|f| key[*f] != J::Null)
        {
            keys.push((k, key["frame"].u()?));
        }
    }
    if keys.is_empty() {
        return Ok(None);
    }
    let root = body.legacy_root(m);
    let rest = m.world(&m.rest);
    let yaw = |w: &World, b: usize| {
        let f = (w[b].decomp().q * rest[b].decomp().q.inv()).rot(body.frame.front);
        J::Num(crate::motion_diff::round4(f.0.atan2(f.2).to_degrees()))
    };
    let rows = keys.into_iter().map(|(k, f)| {
        let w = m.world(&poses[f]);
        arr([
            num(k),
            num(f),
            yaw(&w, root),
            body.head.map_or(J::Null, |h| yaw(&w, h)),
        ])
    });
    Ok(Some(columns(
        &["keypose", "frame", "root_yaw_deg", "head_yaw_deg"],
        rows,
    )))
}

/// The gate's failing measurements: metric, target or pair, max_val.
fn measured(gate: &J) -> R<J> {
    Ok(arr(gate["failures"].list()?.iter().map(|f| {
        let mut row = obj([
            ("metric", f["metric"].clone()),
            ("max_val", f["max_val"].clone()),
        ]);
        for k in ["target", "pair"] {
            if f[k] != J::Null {
                row[k] = f[k].clone();
            }
        }
        row
    })))
}

struct TempAttempts(Vec<std::path::PathBuf>);
impl Drop for TempAttempts {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// How an attempt's gate ranks, smaller first: not PASS, then the count of failures reach owns, then
/// their summed `_cm` values, both before the reply's max_issues cut.
type Rank = (bool, usize, f64);

/// Stage 2 numeric gate on the written clip: bone length, mesh overlap and the auto grip checks.
fn verify_gate(j: &J, fps: f64, checks: Vec<J>) -> R<(J, Rank)> {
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
        .cloned()
        .collect();
    let cm: f64 = owned
        .iter()
        .filter(|f| f["metric"].s().is_ok_and(|s| s.ends_with("_cm")))
        .map(|f| f["max_val"].f().unwrap_or(0.))
        .sum();
    let count = owned.len();
    if let J::Obj(o) = &mut g {
        o.remove("omitted_count");
        if owned.is_empty() {
            o.remove("failures");
            o.insert("status".into(), st("PASS"));
        } else {
            o.insert(
                "failures".into(),
                arr(owned.into_iter().take(crate::gate::max_issues(j))),
            );
        }
    }
    let rank = (g["status"].s().ok() != Some("PASS"), count, cm);
    Ok((g, rank))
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
