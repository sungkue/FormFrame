use super::{blend, lap, pose_budget, qa_gate};
use crate::kinematics::{range, vec3, weight};
use crate::{R, fail, json::*, math::*, model::*, timeline::smoothstep};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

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
pub(super) struct Retime(Vec<[f64; 2]>);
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

/// Base clip events and QA frames moved onto the `n` output frames at `fps`: rescaled from the
/// source fps, then through the retime map when there is one.
pub(super) fn retimed_metadata(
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
        let old = crate::tracks::rate(&events["fps"], fps)?;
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

pub(super) struct BasePoses {
    pub(super) poses: Vec<Vec<Tr>>,
    pub(super) src_n: usize,
    pub(super) keypose_ik_report: Vec<J>,
    pub(super) keypose_facing: Option<J>,
    pub(super) loco_events: J,
    pub(super) loco_report: Option<J>,
}

/// Stage 1: synthesize base pose sequence from `locomotion`, `keyposes`, `source_clip`, or `solve_6dof`.
#[allow(clippy::too_many_arguments)]
pub(super) fn synthesize_base_poses(
    m: &Model,
    j: &J,
    src_clip: Option<&Clip>,
    fps: f64,
    mpu: f64,
    max_morph_f: usize,
    has_loco: bool,
    has_keyposes: bool,
    has_source: bool,
    applied: &mut Vec<J>,
    stage_ms: &mut BTreeMap<&'static str, f64>,
) -> R<BasePoses> {
    let resolve_body = || crate::body::Body::resolve(m, &j["rig_roles"], "rig_roles");
    let mut keypose_ik_report = vec![];
    let mut keypose_facing = None;
    let (mut loco_events, mut loco_report) = (J::Null, None);
    let t = Instant::now();
    let mut src_n = 0usize;
    let poses = if has_loco {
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
        for w in crate::locomotion::collapse_warnings(&built.report, "") {
            crate::system::input_warning(w);
        }
        let mut poses = built.poses;
        let mut last = (poses.len() - 1).max(max_morph_f);
        if let Ok(req_n) = j["frames"].u() {
            last = last.max(req_n.saturating_sub(1));
        }
        pose_budget(last as f64, m)?;
        let hold = poses[poses.len() - 1].clone();
        poses.resize(last + 1, hold);
        applied.push(st("locomotion"));
        (loco_events, loco_report) = (built.events, Some(built.report));
        poses
    } else if has_keyposes {
        let base_poses = if let Some(clip) = src_clip {
            let mut last = (clip.duration * fps).round().max(max_morph_f as f64);
            if let Ok(req_n) = j["frames"].u() {
                last = last.max(req_n.saturating_sub(1) as f64);
            }
            pose_budget(last, m)?;
            let bn = (last as usize).max(usize::from(clip.duration > 0.)) + 1;
            src_n = bn;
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
        keypose_facing = qa_gate::facing(m, &resolve_body()?, &j["keyposes"], &syn)?;
        syn
    } else if has_source {
        let clip = src_clip.unwrap();
        let mut last = (clip.duration * fps).round().max(max_morph_f as f64);
        if let Ok(req_n) = j["frames"].u() {
            last = last.max(req_n.saturating_sub(1) as f64);
        }
        pose_budget(last, m)?;
        let n = (last as usize).max(usize::from(clip.duration > 0.)) + 1;
        src_n = n;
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
    let stage = if has_loco {
        "locomotion"
    } else if has_keyposes {
        "keyposes"
    } else {
        "source"
    };
    lap(stage_ms, stage, t);
    Ok(BasePoses {
        poses,
        src_n,
        keypose_ik_report,
        keypose_facing,
        loco_events,
        loco_report,
    })
}

fn weight_nodes(anim: &J) -> R<Vec<usize>> {
    let mut nodes = Vec::new();
    for c in anim["channels"].list()? {
        if c["target"]["path"].s().ok() == Some("weights") {
            nodes.push(c["target"]["node"].u()?);
        }
    }
    Ok(nodes)
}

/// Source clip time (seconds) corresponding to fractional source frame `src_f`,
/// matching how `synthesize_base_poses` and `retime_poses` map frames to times.
fn src_frame_time(clip: &Clip, src_n: usize, fps: f64, src_f: f64) -> f64 {
    if src_n == 0 {
        return 0.0;
    }
    let last = src_n - 1;
    let time_at = |i: usize| {
        if i == last && clip.duration > 0.0 {
            clip.duration
        } else {
            i as f64 / fps
        }
    };
    let clamped = src_f.clamp(0.0, last as f64);
    let lo = clamped.floor() as usize;
    let hi = (lo + 1).min(last);
    let u = (clamped - lo as f64).clamp(0.0, 1.0);
    let t_lo = time_at(lo);
    let t_hi = time_at(hi);
    t_lo + (t_hi - t_lo) * u
}

pub(super) struct AppendedClip {
    pub(super) clip: Clip,
    pub(super) count: usize,
    pub(super) skip: usize,
    pub(super) weight_nodes: Vec<usize>,
}

pub(super) struct Timeline {
    pub(super) retime: Option<Retime>,
    pub(super) primary_n: usize,
    pub(super) appends: Vec<AppendedClip>,
}

/// Stage 2: apply piecewise-linear `retime` resampling and `append_clips` with inertial transition.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_retime_and_appends(
    m: &Model,
    j: &J,
    poses: &mut Vec<Vec<Tr>>,
    fps: f64,
    applied: &mut Vec<J>,
    warnings: &mut Vec<J>,
    stage_ms: &mut BTreeMap<&'static str, f64>,
) -> R<Timeline> {
    let retime = if j["retime"] != J::Null {
        let t = Instant::now();
        let r = Retime::parse(&j["retime"], poses.len())?;
        pose_budget(r.last_out(), m)?;
        *poses = retime_poses(m, poses, &r);
        applied.push(st("retime"));
        lap(stage_ms, "retime", t);
        Some(r)
    } else {
        None
    };
    let primary_n = poses.len();
    let mut appends = Vec::new();
    for entry in j["append_clips"].list()? {
        let name = entry["clip"].s()?;
        let clip = m.clip(name)?;
        let count =
            ((clip.duration * fps).round() as usize).max(usize::from(clip.duration > 0.)) + 1;
        let inertialize = entry["transition_mode"].s().unwrap_or("inertialize") == "inertialize";
        let skip = usize::from(inertialize);
        if count == 1 && inertialize {
            warnings.push(st(
                "append_clips added no frames: source clip has zero duration",
            ));
            continue;
        }
        let total = poses.len().saturating_add(count - skip);
        pose_budget(total as f64 - 1., m)?;
        let wnodes = if name == "@rest" {
            Vec::new()
        } else {
            weight_nodes(m.animation(name)?)?
        };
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
        poses.extend(appended.into_iter().skip(skip));
        appends.push(AppendedClip {
            clip,
            count,
            skip,
            weight_nodes: wnodes,
        });
        applied.push(st("append_clips"));
    }
    Ok(Timeline {
        retime,
        primary_n,
        appends,
    })
}

pub(super) struct LayerOut {
    pub(super) events: J,
    pub(super) qa: J,
    pub(super) look_at: Option<J>,
    pub(super) solve_6dof_report: Option<J>,
    pub(super) ik_report: Option<J>,
    pub(super) loop_blend_count: usize,
    pub(super) tolerance: Option<(f64, f64)>,
}

/// Stage 3: apply pose layers, deltas, hand poses, micro-motion, smoothing, 6-DoF trajectory,
/// retimed metadata/events, mirror, additive layers, IK targets, loop blend, and compression config.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_pose_layers(
    m: &Model,
    j: &J,
    poses: &mut [Vec<Tr>],
    fps: f64,
    config: &J,
    src_clip: Option<&Clip>,
    src_anim: Option<&J>,
    loco_events: J,
    retime: Option<&Retime>,
    has_6dof: bool,
    applied: &mut Vec<J>,
    warnings: &mut Vec<J>,
    stage_ms: &mut BTreeMap<&'static str, f64>,
) -> R<LayerOut> {
    let n = poses.len();
    let resolve_body = || crate::body::Body::resolve(m, &j["rig_roles"], "rig_roles");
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
        if crate::micro_motion::apply_breathing(m, &body, poses, fps, &j["breathing"])? {
            applied.push(st("breathing"));
        } else if j["breathing"] != J::Null {
            warnings.push(st(
                "breathing changed nothing: no chest or spine bone; set rig_roles.chest or rig_roles.spine",
            ));
        }
        if crate::micro_motion::apply_idle_sway(m, &body, poses, fps, &j["idle_sway"])? {
            applied.push(st("idle_sway"));
        }
        if j["look_at"] != J::Null {
            look_at = Some(crate::micro_motion::look_at(
                m,
                &body,
                poses,
                fps,
                &j["look_at"],
            )?);
            applied.push(st("look_at"));
        }
    }
    if !j["smooth_spans"].list()?.is_empty() {
        apply_smooth_spans(m, poses, &j["smooth_spans"])?;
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
        let t = Instant::now();
        let traj = crate::dynamics::solver6dof::solve(spec, fps, dur)?;
        lap(stage_ms, "solve_6dof", t);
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
    let (base_events, base_qa) = match (src_clip, src_anim) {
        (Some(clip), Some(src)) => (src["extras"]["formframe_events"].clone(), clip.qa.clone()),
        _ => (loco_events, J::Null),
    };
    let (mut events, mut qa) = retimed_metadata(base_events, base_qa, n, fps, retime)?;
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
        let mut ids = BTreeMap::new();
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
        for pose in poses.iter_mut() {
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
    let t = Instant::now();
    let ik_report = crate::reach::apply_ik_targets(m, poses, &j["ik_targets"])?;
    if ik_report.is_some() {
        applied.push(st("ik_targets"));
        lap(stage_ms, "ik_targets", t);
    }
    let mut loop_blend_count = 0usize;
    if j["loop_blend_frames"] != J::Null {
        let count = j["loop_blend_frames"].u()?.min(n.saturating_sub(1));
        if j["loop_blend_frames"].u()? == 0 {
            return fail("loop_blend_frames must be positive");
        }
        loop_blend_count = count;
        let first = poses[0].clone();
        for (k, pose) in poses[n - count..].iter_mut().enumerate() {
            let w = smoothstep((k + 1) as f64 / count as f64);
            for (p, &start) in pose.iter_mut().zip(&first) {
                *p = blend(*p, start, w)
            }
        }
        applied.push(st("loop_blend"));
    }
    let bake_keys = j["bake_to_clip"] == J::Bool(true);
    if bake_keys && j["reach_ik"].list()?.is_empty() {
        return fail("bake_to_clip requires non-empty reach_ik");
    }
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
    Ok(LayerOut {
        events,
        qa,
        look_at,
        solve_6dof_report,
        ik_report,
        loop_blend_count,
        tolerance,
    })
}

/// Stage 4: resample base morph weight tracks to match the output timeline and layer authored `morph_keys`.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_morph_tracks(
    m: &Model,
    j: &J,
    src_clip: Option<&Clip>,
    src_anim: Option<&J>,
    src_n: usize,
    timeline: &Timeline,
    n: usize,
    fps: f64,
    loop_blend_count: usize,
    applied: &mut Vec<J>,
) -> R<BTreeMap<usize, Vec<f32>>> {
    let morph_entries = j["morph_keys"].list()?;
    let explicit_morph_keys = !morph_entries.is_empty();
    let orig_src_frames = src_clip
        .map(|c| ((c.duration * fps).round() as usize).max(usize::from(c.duration > 0.)) + 1);
    let timeline_changed = timeline.retime.is_some()
        || !timeline.appends.is_empty()
        || loop_blend_count > 0
        || orig_src_frames.is_some_and(|orig| n != orig);
    if !timeline_changed && !explicit_morph_keys {
        return Ok(BTreeMap::new());
    }

    let mut nodes = BTreeSet::new();
    if let Some(anim) = src_anim {
        nodes.extend(weight_nodes(anim)?);
    }
    for seg in &timeline.appends {
        nodes.extend(&seg.weight_nodes);
    }

    let mut authored = BTreeSet::new();
    let mut parsed_entries = Vec::with_capacity(morph_entries.len());
    for entry in morph_entries {
        let node = m.id(entry["node"].s()?)?;
        let target = entry["target"].u()?;
        let defaults = m.morph_defaults(node)?;
        let width = defaults.len();
        if target >= width || !authored.insert((node, target)) {
            return fail("duplicate or invalid morph target");
        }
        let keys = entry["keys"]
            .items()?
            .iter()
            .map(|k| k.numbers::<2>())
            .collect::<R<Vec<_>>>()?;
        if keys.is_empty() || keys.windows(2).any(|s| s[0][0] >= s[1][0]) {
            return fail("morph frames must increase");
        }
        nodes.insert(node);
        parsed_entries.push((node, target, width, keys, &entry["curve"]));
    }

    let mut morph = BTreeMap::new();
    for node in nodes {
        let defaults = m.morph_defaults(node)?;
        let width = defaults.len();
        if width == 0 {
            continue;
        }
        crate::dynamics::check_track_size(
            "clip-edit morph_keys",
            n as f64,
            width * std::mem::size_of::<f32>(),
            "key fewer morph targets or shorten the clip",
        )?;
        let mut values = Vec::with_capacity(n * width);
        for f in 0..timeline.primary_n {
            let src_f = timeline
                .retime
                .as_ref()
                .map_or(f as f64, |r| r.src(f as f64));
            let row = if let Some(clip) = src_clip {
                clip.weights(node, src_frame_time(clip, src_n, fps, src_f), &defaults)
            } else {
                defaults.clone()
            };
            values.extend(row.into_iter().map(|v| v as f32));
        }
        for seg in &timeline.appends {
            for i in seg.skip..seg.count {
                let t = (i as f64 / fps).min(seg.clip.duration);
                values.extend(
                    seg.clip
                        .weights(node, t, &defaults)
                        .into_iter()
                        .map(|v| v as f32),
                );
            }
        }
        debug_assert_eq!(values.len(), n * width);
        if loop_blend_count > 0 && n > loop_blend_count {
            let first = values[..width].to_vec();
            for (k, row) in values[(n - loop_blend_count) * width..]
                .chunks_exact_mut(width)
                .enumerate()
            {
                let w = smoothstep((k + 1) as f64 / loop_blend_count as f64) as f32;
                for (v, &start) in row.iter_mut().zip(&first) {
                    *v += (start - *v) * w;
                }
            }
        }
        morph.insert(node, values);
    }

    for (node, target, width, keys, curve) in parsed_entries {
        let values = morph.get_mut(&node).expect("morph node initialized");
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
            row[target] = (a[1] + (b[1] - a[1]) * crate::timeline::ease(curve, u)?) as f32;
        }
    }
    if explicit_morph_keys {
        applied.push(st("morph_keys"));
    }
    Ok(morph)
}

pub(super) struct SecondaryOut {
    pub(super) before: usize,
    pub(super) after: usize,
    pub(super) reach: Option<crate::reach::ReachOut>,
    pub(super) reach_ms: f64,
    pub(super) physics: Option<(J, Vec<String>)>,
    pub(super) total_start: Instant,
}

/// Stage 5: verify output paths, run `reach_ik` and `bake_physics`, and export the glTF animation.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_secondary_and_export(
    m: &Model,
    j: &J,
    poses: &mut [Vec<Tr>],
    fps: f64,
    unit_cm: f64,
    qa: &J,
    events: &J,
    tolerance: Option<(f64, f64)>,
    src_anim: Option<&J>,
    morph: BTreeMap<usize, Vec<f32>>,
    output: &Path,
    bake_keys: bool,
    stage_ms: &mut BTreeMap<&'static str, f64>,
) -> R<SecondaryOut> {
    if output.exists() {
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
    let total_start = Instant::now();
    let reach_t0 = Instant::now();
    let reach = crate::reach::apply_reach(m, poses, &j["reach_ik"], unit_cm)?;
    let reach_ms = reach_t0.elapsed().as_secs_f64() * 1e3;
    if reach.is_some() {
        lap(stage_ms, "reach_ik", reach_t0);
    }
    let physics = if j["bake_physics"] != J::Null {
        let t = Instant::now();
        let baked = crate::physics::bake_clip(m, poses, fps, &j["bake_physics"])?;
        lap(stage_ms, "bake_physics", t);
        Some(baked)
    } else {
        None
    };
    let t = Instant::now();
    let (before, after) = export_animation(
        m,
        j["clip"].s()?,
        fps,
        poses,
        j["interpolation"].s().ok() == Some("bezier"),
        output,
        AnimationOptions {
            keep_static_bones: j["keep_static_bones"] == J::Bool(true),
            qa: (*qa != J::Null).then_some(qa),
            events: (*events != J::Null).then_some(events),
            tolerance,
            source: src_anim,
            morph,
        },
    )?;
    lap(stage_ms, "export", t);
    Ok(SecondaryOut {
        before,
        after,
        reach,
        reach_ms,
        physics,
        total_start,
    })
}
