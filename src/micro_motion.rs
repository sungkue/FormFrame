use crate::{
    R, fail,
    json::*,
    kinematics::{axis, range, turn, vec3, weight},
    math::*,
    model::Model,
    pose_synth::{RigRoles, turn_world_axes},
    timeline::smoothstep,
};
use std::{f64::consts::TAU, path::Path};

fn opt_range(j: &J, k: &str, default: f64, lo: f64, hi: f64) -> R<f64> {
    let v = j[k].opt_f(default)?;
    if !(lo..=hi).contains(&v) {
        return fail(&format!(
            "micro-motion parameter '{k}' = {v}: accepted {lo}..={hi}"
        ));
    }
    Ok(v)
}

fn frame_envelope(spec: &J, n: usize) -> R<(usize, usize, Vec<f64>)> {
    let (a, b) = range(spec, n)?;
    let ein = spec["ease_in_f"].opt_u(0)?;
    let eout = spec["ease_out_f"].opt_u(0)?;
    let ease = |d: usize, k: usize| {
        if k == 0 {
            1.0
        } else {
            smoothstep(d as f64 / k as f64)
        }
    };
    let mut env = vec![0.0; n];
    for (f, dst) in env.iter_mut().enumerate().take(b + 1).skip(a) {
        *dst = ease(f - a, ein).min(ease(b - f, eout));
    }
    Ok((a, b, env))
}

fn loop_omega(rate_hz: f64, dur: f64, loop_safe: bool) -> f64 {
    if loop_safe && dur > 1e-8 {
        let cycles = (rate_hz * dur).round().max(1.0);
        TAU * cycles / dur
    } else {
        TAU * rate_hz
    }
}

pub fn apply_breathing(
    m: &Model,
    roles: &RigRoles,
    poses: &mut [Vec<Tr>],
    fps: f64,
    spec: &J,
) -> R<bool> {
    if *spec == J::Null {
        return Ok(false);
    }
    let n = poses.len();
    let (a, b, env) = frame_envelope(spec, n)?;
    let rate_hz = opt_range(spec, "rate_hz", 0.28, 0.0, f64::INFINITY)?;
    let chest_deg = opt_range(spec, "chest_deg", 2.2, 0.0, f64::INFINITY)?;
    let spine_deg = opt_range(spec, "spine_deg", 1.0, 0.0, f64::INFINITY)?;
    let shoulder_deg = opt_range(spec, "shoulder_deg", 1.8, 0.0, f64::INFINITY)?;
    let phase_rad = spec["phase_rad"].opt_f(0.0)?;
    let loop_safe = spec["loop_safe"] == J::Bool(true);
    let dur = (b.saturating_sub(a)) as f64 / fps.max(1e-6);
    let omega = loop_omega(rate_hz, dur, loop_safe);

    let w_breath = |phi: f64| 0.5 * phi.sin() - 0.12 * (2.0 * phi).sin();

    for f in a..=b {
        let t = (f - a) as f64 / fps.max(1e-6);
        let phi = omega * t + phase_rad;
        let g = env[f];
        let val = w_breath(phi) * g;
        let sh_val = w_breath(phi - 0.35) * g;

        if let Some(sp) = roles.spine
            && spine_deg.abs() > 1e-9
        {
            turn_world_axes(
                m,
                &mut poses[f],
                sp,
                roles.lateral,
                V::Y,
                roles.forward,
                V(spine_deg * val, 0.0, 0.0),
            );
        }
        if let Some(ch) = roles.chest
            && chest_deg.abs() > 1e-9
        {
            turn_world_axes(
                m,
                &mut poses[f],
                ch,
                roles.lateral,
                V::Y,
                roles.forward,
                V(chest_deg * val, 0.0, 0.0),
            );
        }
        if shoulder_deg.abs() > 1e-9 {
            for (sh_opt, sign) in [(roles.shoulder_l, 1.0), (roles.shoulder_r, -1.0)] {
                if let Some(sh) = sh_opt {
                    turn_world_axes(
                        m,
                        &mut poses[f],
                        sh,
                        roles.lateral,
                        V::Y,
                        roles.forward,
                        V(0.0, 0.0, sign * shoulder_deg * sh_val),
                    );
                }
            }
        }
    }
    Ok(true)
}

pub fn apply_idle_sway(
    m: &Model,
    roles: &RigRoles,
    poses: &mut [Vec<Tr>],
    fps: f64,
    spec: &J,
) -> R<bool> {
    if *spec == J::Null {
        return Ok(false);
    }
    let n = poses.len();
    let (a, b, env) = frame_envelope(spec, n)?;
    let rate_hz = opt_range(spec, "rate_hz", 0.22, 0.0, f64::INFINITY)?;
    let pelvis_shift_m = opt_range(spec, "pelvis_shift_m", 0.018, 0.0, f64::INFINITY)?;
    let fore_aft_m = opt_range(spec, "fore_aft_m", 0.006, 0.0, f64::INFINITY)?;
    let spine_counter_deg = opt_range(spec, "spine_counter_deg", 2.0, 0.0, f64::INFINITY)?;
    let phase_rad = spec["phase_rad"].opt_f(0.0)?;
    let loop_safe = spec["loop_safe"] == J::Bool(true);
    let dur = (b.saturating_sub(a)) as f64 / fps.max(1e-6);
    let omega = loop_omega(rate_hz, dur, loop_safe);

    let shift_bone = roles.pelvis.or(roles.root).unwrap_or(0);
    let torso_bones: Vec<usize> = [roles.spine, roles.chest].into_iter().flatten().collect();

    for f in a..=b {
        let t = (f - a) as f64 / fps.max(1e-6);
        let phi = omega * t + phase_rad;
        let g = env[f];
        let world_shift = (roles.lateral * (phi.sin() * pelvis_shift_m)
            + roles.forward * ((2.0 * phi).sin() * fore_aft_m))
            * g;

        let w = m.world(&poses[f]);
        let local_shift = m.parent[shift_bone].map_or(world_shift, |pi| w[pi].inv_dir(world_shift));
        poses[f][shift_bone].t = poses[f][shift_bone].t + local_shift;

        if !torso_bones.is_empty() && spine_counter_deg.abs() > 1e-9 {
            let share = 1.0 / torso_bones.len() as f64;
            let roll = -phi.sin() * spine_counter_deg * g * share;
            for &tb in &torso_bones {
                turn_world_axes(
                    m,
                    &mut poses[f],
                    tb,
                    roles.lateral,
                    V::Y,
                    roles.forward,
                    V(0.0, 0.0, roll),
                );
            }
        }
    }
    Ok(true)
}

#[allow(clippy::large_enum_variant)]
enum LookTarget {
    Static(V),
    Keys(Vec<(f64, V)>),
    Actor {
        model: Model,
        clip_idx: usize,
        bone: Option<usize>,
        offset: V,
    },
}

/// How `look_at` turns the head (`look_at.mode`).
#[derive(Clone, Copy, PartialEq)]
enum LookMode {
    /// The eased yaw/pitch toward the target is added on top of the clip's neck and head rotation;
    /// target_keys positions are interpolated linearly.
    Additive,
    /// The head's rest-facing axis is turned onto the target from wherever the clip's head faces;
    /// between target_keys the direction from the head turns along the shortest arc.
    Aim,
}

impl LookTarget {
    /// Unit aim direction from `from` at frame `f` (zero when the target sits at `from`).
    fn aim(&self, f: usize, fps: f64, from: V, mode: LookMode) -> V {
        let to = match self {
            Self::Static(v) => *v,
            Self::Keys(ks) => {
                let ff = f as f64;
                if ff <= ks[0].0 {
                    ks[0].1
                } else if ff >= ks.last().unwrap().0 {
                    ks.last().unwrap().1
                } else {
                    let hi = ks.partition_point(|k| k.0 < ff).min(ks.len() - 1);
                    let lo = hi.saturating_sub(1);
                    let span = (ks[hi].0 - ks[lo].0).max(1e-9);
                    let u = ((ff - ks[lo].0) / span).clamp(0.0, 1.0);
                    if mode == LookMode::Aim {
                        let (da, db) = ((ks[lo].1 - from).unit(), (ks[hi].1 - from).unit());
                        if da.len() > 0.5 && db.len() > 0.5 {
                            return Q::default().slerp(Q::arc(da, db), u).rot(da).unit();
                        }
                    }
                    ks[lo].1.lerp(ks[hi].1, u)
                }
            }
            Self::Actor {
                model,
                clip_idx,
                bone,
                offset,
            } => {
                let t = f as f64 / fps.max(1e-6);
                let w = model
                    .clip(&format!("#{clip_idx}"))
                    .map_or_else(|_| model.world(&model.rest), |c| c.world(model, t));
                bone.map_or_else(
                    || model.order.first().map_or(*offset, |&r| w[r].pt(*offset)),
                    |b| w[b].pt(*offset),
                )
            }
        };
        (to - from).unit()
    }
}

/// Turns neck and head toward the target (`LookMode`), limited per frame to max_yaw_deg /
/// max_pitch_deg measured in the chest frame. None without a look_at spec, else the report: the
/// facing axis used and the frame spans where the achieved aim is off the wanted one.
pub fn look_at(
    m: &Model,
    roles: &RigRoles,
    poses: &mut [Vec<Tr>],
    fps: f64,
    spec: &J,
) -> R<Option<J>> {
    if *spec == J::Null {
        return Ok(None);
    }
    let head = roles
        .head
        .or(roles.neck)
        .ok_or("look_at requires a head or neck bone")?;
    let neck = roles.neck.filter(|&nk| nk != head);

    let has_static = spec["target"] != J::Null;
    let has_keys = spec["target_keys"] != J::Null;
    let has_actor = spec["target_actor"] != J::Null;
    let src_count = usize::from(has_static) + usize::from(has_keys) + usize::from(has_actor);
    if src_count != 1 {
        return fail("look_at requires exactly one of target, target_keys, or target_actor");
    }

    let tgt = if has_static {
        LookTarget::Static(vec3(&spec["target"])?)
    } else if has_keys {
        let raw = spec["target_keys"].list()?;
        if raw.is_empty() {
            return fail("look_at.target_keys cannot be empty");
        }
        let mut ks = Vec::with_capacity(raw.len());
        let mut prev_t = f64::NEG_INFINITY;
        for row in raw {
            let nums = row.numbers::<4>()?;
            if nums[0] < 0.0 || nums[0] <= prev_t {
                return fail("look_at.target_keys frames must strictly increase from >= 0");
            }
            prev_t = nums[0];
            ks.push((nums[0], V(nums[1], nums[2], nums[3])));
        }
        LookTarget::Keys(ks)
    } else {
        let ta = &spec["target_actor"];
        let amodel = Model::rig(Path::new(ta["model"].s()?))?;
        let cname = ta["clip"].s()?;
        let _ = amodel.clip(cname)?;
        let cidx = amodel.doc["animations"]
            .list()?
            .iter()
            .position(|c| c["name"].s().ok() == Some(cname))
            .or_else(|| cname.strip_prefix('#').and_then(|s| s.parse().ok()))
            .unwrap_or(0);
        let abone = ta["bone"].s().ok().map(|b| amodel.id(b)).transpose()?;
        let offset = vec3(&ta["offset"])?;
        LookTarget::Actor {
            model: amodel,
            clip_idx: cidx,
            bone: abone,
            offset,
        }
    };

    let mode = match &spec["mode"] {
        J::Null => LookMode::Additive,
        v => match v.s()? {
            "additive" => LookMode::Additive,
            "aim" => LookMode::Aim,
            other => return fail(&format!("look_at.mode '{other}': accepted additive, aim")),
        },
    };
    let n = poses.len();
    let (a, b, env) = frame_envelope(spec, n)?;
    let w_strength = weight(&spec["weight"])?;
    let max_yaw = opt_range(spec, "max_yaw_deg", 55.0, 0.0, f64::INFINITY)?;
    let max_pitch = opt_range(spec, "max_pitch_deg", 35.0, 0.0, f64::INFINITY)?;
    let neck_share = opt_range(spec, "neck_share", 0.4, 0.0, 1.0)?;
    let lag_s = opt_range(spec, "lag_s", 0.12, 0.0, f64::INFINITY)?;
    // per axis: frames whose requested angle passed its limit, and the largest requested |angle|
    let mut clamped = [(Vec::new(), 0f64), (Vec::new(), 0f64)];
    // the model's front at rest: the caller's `forward`, else the rig's left/right limbs at rest
    let (front, front_source) = if spec["forward"] != J::Null {
        let v = vec3(&spec["forward"])?.unit();
        if v.len() < 0.5 {
            return fail("look_at.forward cannot be zero");
        }
        (v, "caller")
    } else {
        (roles.forward, "rest_derived")
    };

    let rest_world = m.world(&m.rest);
    let base_ref = roles
        .chest
        .or(roles.spine)
        .or(roles.pelvis)
        .or(m.parent[head]);
    let rest_base_q_inv = base_ref.map_or(Q::default(), |bi| rest_world[bi].decomp().q.inv());
    let local_base_fwd = rest_base_q_inv.rot(front).unit();
    let local_base_up = rest_base_q_inv.rot(V::Y).unit();
    // the head faces `front` at rest; its own rotation carries that axis through the clip (mode aim
    // turns it onto the target; both modes measure the achieved aim along it)
    let head_fwd = rest_world[head].decomp().q.inv().rot(front).unit();

    let dt = 1.0 / fps.max(1e-6);
    let alpha_neck = if lag_s * 0.65 <= 1e-6 {
        1.0
    } else {
        1.0 - (-dt / (lag_s * 0.65)).exp()
    };
    let alpha_head = if lag_s <= 1e-6 {
        1.0
    } else {
        1.0 - (-dt / lag_s).exp()
    };

    let mut state_neck = (0.0f64, 0.0f64);
    let mut state_head = (0.0f64, 0.0f64);
    // per frame: effective weight, wanted and achieved [yaw, pitch] in the chest frame, and which
    // axis hit its limit
    let mut rows = Vec::with_capacity(b + 1 - a);

    for f in a..=b {
        let world = m.world(&poses[f]);
        let (fwd, up) = if let Some(bi) = base_ref {
            let bq = world[bi].decomp().q;
            (bq.rot(local_base_fwd).unit(), bq.rot(local_base_up).unit())
        } else {
            (front, V::Y)
        };
        let lat = up.cross(fwd).unit();
        let dir = tgt.aim(f, fps, world[head].1, mode);
        let want = if dir.len() > 0.5 {
            yaw_pitch(dir, fwd, lat, up)
        } else {
            [0.0, 0.0]
        };
        let mut limited = [false; 2];
        for (((frames, worst), hit), (angle, limit)) in clamped
            .iter_mut()
            .zip(&mut limited)
            .zip(want.into_iter().zip([max_yaw, max_pitch]))
        {
            if angle.abs() > limit {
                frames.push(f);
                *worst = worst.max(angle.abs());
                *hit = true;
            }
        }
        let (want_yaw, want_pitch) = (
            want[0].clamp(-max_yaw, max_yaw),
            want[1].clamp(-max_pitch, max_pitch),
        );

        if f == a {
            state_neck = (want_yaw, want_pitch);
            state_head = (want_yaw, want_pitch);
        } else {
            state_neck.0 += (want_yaw - state_neck.0) * alpha_neck;
            state_neck.1 += (want_pitch - state_neck.1) * alpha_neck;
            state_head.0 += (want_yaw - state_head.0) * alpha_head;
            state_head.1 += (want_pitch - state_head.1) * alpha_head;
        }

        let eff = w_strength * env[f];
        // where the head's rest-facing axis points, [yaw, pitch] in the chest frame
        let facing = |hm: M| yaw_pitch(hm.decomp().q.rot(head_fwd), fwd, lat, up);
        let achieved = if eff <= 0.0 {
            facing(world[head])
        } else {
            match mode {
                LookMode::Additive => {
                    let head_share = if neck.is_some() {
                        1.0 - neck_share
                    } else {
                        1.0
                    };
                    if let Some(nk) = neck
                        && neck_share > 0.0
                    {
                        let q = (axis(up, state_neck.0 * neck_share * eff)
                            * axis(lat, state_neck.1 * neck_share * eff))
                        .unit();
                        turn(m, &mut poses[f], &world, nk, q);
                    }
                    if head_share > 0.0 {
                        let q = (axis(up, state_head.0 * head_share * eff)
                            * axis(lat, state_head.1 * head_share * eff))
                        .unit();
                        let w_cur = m.world(&poses[f]);
                        turn(m, &mut poses[f], &w_cur, head, q);
                    }
                }
                LookMode::Aim => {
                    // angles are taken from where the head faces now: the chest frame turned onto
                    // its facing
                    let cur = facing(world[head]);
                    let r0 = (axis(up, cur[0]) * axis(lat, cur[1])).unit();
                    let (hf, hl, hu) = (r0.rot(fwd), r0.rot(lat), r0.rot(up));
                    let toward = |s: (f64, f64)| {
                        yaw_pitch((axis(up, s.0) * axis(lat, s.1)).rot(fwd), hf, hl, hu)
                    };
                    let (rel_neck, rel_head) = (toward(state_neck), toward(state_head));
                    let neck = neck.filter(|_| neck_share > 0.0);
                    let head_share = if neck.is_some() {
                        1.0 - neck_share
                    } else {
                        1.0
                    };
                    let share = if neck.is_some() { neck_share } else { 0.0 };
                    if let Some(nk) = neck {
                        let q = (axis(hu, rel_neck[0] * share * eff)
                            * axis(hl, rel_neck[1] * share * eff))
                        .unit();
                        turn(m, &mut poses[f], &world, nk, q);
                    }
                    // the head takes the rest of the turn, from wherever the neck left it
                    let fin =
                        [0, 1].map(|k| eff * (share * rel_neck[k] + head_share * rel_head[k]));
                    let w_cur = m.world(&poses[f]);
                    let now = yaw_pitch(w_cur[head].decomp().q.rot(head_fwd), hf, hl, hu);
                    let q =
                        (axis(hu, fin[0]) * axis(hl, fin[1] - now[1]) * axis(hu, -now[0])).unit();
                    turn(m, &mut poses[f], &w_cur, head, q);
                }
            }
            facing(m.world(&poses[f])[head])
        };
        rows.push((f, eff, want, achieved, limited));
    }
    for ((frames, worst), (field, limit)) in clamped.iter().zip([
        ("look_at.max_yaw_deg", max_yaw),
        ("look_at.max_pitch_deg", max_pitch),
    ]) {
        if !frames.is_empty() {
            crate::system::adjusted(
                field,
                obj([
                    ("max_requested_deg", J::Num(*worst)),
                    ("frames", st(&crate::gate::merge_frames(frames))),
                ]),
                J::Num(limit),
                "look_at_clamped",
            );
        }
    }
    // spans of full-weight frames whose achieved aim is more than 0.5 deg off the wanted one, with
    // the values of the span's worst frame (below full weight the aim is partial by request)
    let off = |r: &(usize, f64, [f64; 2], [f64; 2], [bool; 2])| {
        if r.1 < 1.0 {
            return 0.0;
        }
        ((r.2[0] - r.3[0] + 180.).rem_euclid(360.) - 180.)
            .abs()
            .max((r.2[1] - r.3[1]).abs())
    };
    let tenth = |x: f64| J::Num((x * 10.).round() / 10.);
    let mut cols: [Vec<J>; 9] = Default::default();
    for span in rows.chunk_by(|x, y| (off(x) > 0.5) == (off(y) > 0.5)) {
        if off(&span[0]) <= 0.5 {
            continue;
        }
        let worst = span.iter().max_by(|x, y| off(*x).total_cmp(&off(*y))).unwrap();
        let limited = |k: usize| num(span.iter().filter(|r| r.4[k]).count());
        let values = [
            num(span[0].0),
            num(span[span.len() - 1].0),
            num(worst.0),
            tenth(worst.2[0]),
            tenth(worst.2[1]),
            tenth(worst.3[0]),
            tenth(worst.3[1]),
            limited(0),
            limited(1),
        ];
        for (col, v) in cols.iter_mut().zip(values) {
            col.push(v);
        }
    }
    let unit = |v: V| nums(v.a().map(|x| (x * 1e4).round() / 1e4));
    let mut report = obj([
        ("head_bone", st(&m.names[head])),
        ("forward", unit(front)),
        ("forward_source", st(front_source)),
        ("head_local_forward", unit(head_fwd)),
    ]);
    if !cols[0].is_empty() {
        let names = [
            "from",
            "to",
            "frame",
            "wanted_yaw_deg",
            "wanted_pitch_deg",
            "achieved_yaw_deg",
            "achieved_pitch_deg",
            "yaw_limited_frames",
            "pitch_limited_frames",
        ];
        report["off_spans"] = J::Obj(
            names
                .into_iter()
                .zip(cols)
                .map(|(k, c)| (k.to_string(), arr(c)))
                .collect(),
        );
    }
    Ok(Some(report))
}

/// [yaw, pitch] in degrees of direction `d` in the frame (fwd, lat, up): yaw toward lat, pitch
/// positive below the fwd-lat plane.
fn yaw_pitch(d: V, fwd: V, lat: V, up: V) -> [f64; 2] {
    let (xf, xl, xu) = (d.dot(fwd), d.dot(lat), d.dot(up));
    let horiz = (xf * xf + xl * xl).sqrt().max(1e-8);
    [xl.atan2(xf).to_degrees(), (-xu.atan2(horiz)).to_degrees()]
}

/// Stateless gaze turn used by `shot` actors (`actors[].look_at`): splits the yaw/pitch toward
/// `target` (model space) over chest / neck / head and scales it by `w`. Yaw is limited to
/// `g.max_deg`, pitch to `g.max_deg` and 60°. Returns the largest requested |angle| (deg) of an
/// axis that hit its limit, None when neither did.
pub(crate) fn look_toward(
    m: &Model,
    pose: &mut [Tr],
    g: &crate::shot_beats::LookGoal,
    target: V,
    w: f64,
) -> Option<f64> {
    let world = m.world(pose);
    let (fwd, up) = if let Some(b) = g.base {
        let q = world[b].decomp().q;
        (q.rot(g.local_fwd).unit(), q.rot(g.local_up).unit())
    } else {
        (g.local_fwd, g.local_up)
    };
    let lat = up.cross(fwd).unit();
    let dir = (target - world[g.head].1).unit();
    if dir.len() < 0.5 || lat.len() < 0.5 {
        return None;
    }
    let (xf, xl, xu) = (dir.dot(fwd), dir.dot(lat), dir.dot(up));
    let horiz = (xf * xf + xl * xl).sqrt().max(1e-8);
    let pitch_cap = g.max_deg.min(60.);
    let (want_yaw, want_pitch) = (xl.atan2(xf).to_degrees(), (-xu.atan2(horiz)).to_degrees());
    let clamped = [(want_yaw, g.max_deg), (want_pitch, pitch_cap)]
        .into_iter()
        .filter(|(a, cap)| a.abs() > *cap)
        .map(|(a, _)| a.abs())
        .reduce(f64::max);
    let yaw = want_yaw.clamp(-g.max_deg, g.max_deg) * w;
    let pitch = want_pitch.clamp(-pitch_cap, pitch_cap) * w;
    let chest = g.chest.filter(|&c| c != g.head && Some(c) != g.neck);
    let neck = g.neck.filter(|&n| n != g.head);
    let chest_share = if chest.is_some() { 0.15 } else { 0. };
    let neck_share = if neck.is_some() { 0.35 } else { 0. };
    let head_share = 1. - chest_share - neck_share;
    for (bone, share) in [
        (chest, chest_share),
        (neck, neck_share),
        (Some(g.head), head_share),
    ] {
        let Some(bone) = bone else { continue };
        if share <= 0. {
            continue;
        }
        let q = (crate::kinematics::axis(up, yaw * share)
            * crate::kinematics::axis(lat, pitch * share))
        .unit();
        let current = m.world(pose);
        turn(m, pose, &current, bone, q);
    }
    clamped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    fn mini_humanoid() -> Model {
        Model {
            deps: vec![],
            doc: J::Null,
            bin: vec![],
            names: [
                "pelvis",
                "spine",
                "chest",
                "neck",
                "head",
                "upper_arm.L",
                "upper_arm.R",
            ]
            .map(String::from)
            .to_vec(),
            parent: vec![None, Some(0), Some(1), Some(2), Some(3), Some(2), Some(2)],
            order: vec![0, 1, 2, 3, 4, 5, 6],
            rest: vec![
                Tr {
                    t: V(0.0, 0.9, 0.0),
                    ..Tr::default()
                },
                Tr {
                    t: V(0.0, 0.2, 0.0),
                    ..Tr::default()
                },
                Tr {
                    t: V(0.0, 0.25, 0.0),
                    ..Tr::default()
                },
                Tr {
                    t: V(0.0, 0.15, 0.0),
                    ..Tr::default()
                },
                Tr {
                    t: V(0.0, 0.12, 0.0),
                    ..Tr::default()
                },
                Tr {
                    t: V(0.2, 0.1, 0.0),
                    ..Tr::default()
                },
                Tr {
                    t: V(-0.2, 0.1, 0.0),
                    ..Tr::default()
                },
            ],
            meshes: vec![],
        }
    }

    #[test]
    fn loop_safe_breathing_and_delayed_look_at() {
        let m = mini_humanoid();
        let roles = RigRoles::resolve(&m);
        let mut poses = vec![m.rest.clone(); 31];
        let spec = parse(br#"{"rate_hz":0.5,"chest_deg":4.0,"loop_safe":true}"#).unwrap();
        assert!(apply_breathing(&m, &roles, &mut poses, 30.0, &spec).unwrap());
        assert!(poses[0][2].q.dot(poses[30][2].q).abs() > 0.999999);
        assert!(poses[7][2].q.dot(m.rest[2].q).abs() < 0.9999);

        let mut look_poses = vec![m.rest.clone(); 16];
        let look_spec = parse(
            br#"{"target_keys":[[0,0,1.62,2.0],[2,2.0,1.62,0.5]],"lag_s":0.25,"neck_share":0.5}"#,
        )
        .unwrap();
        assert!(look_at(&m, &roles, &mut look_poses, 30.0, &look_spec).unwrap().is_some());
        // After step target change at frame 2, neck leads head at frame 3 (ratio closer to full turn)
        let nk_turn = 2.0 * (look_poses[3][3].q.inv() * m.rest[3].q).0.len();
        let hd_turn = 2.0 * (look_poses[3][4].q.inv() * m.rest[4].q).0.len();
        assert!(
            nk_turn > hd_turn,
            "neck={nk_turn} should lead head={hd_turn}"
        );
    }

    #[test]
    fn look_at_keys_turn_the_aim_not_the_point() {
        let m = mini_humanoid();
        let roles = RigRoles::resolve(&m);
        let h = m.world(&m.rest)[4].1;
        // keys 45 deg left and right of the head at different distances: halfway the aim is ahead
        // (a lerped point would sit about 27 deg to one side)
        let (l, r) = (h + V(1.0, 0.0, 1.0), h + V(-3.0, 0.0, 3.0));
        let spec = parse(
            format!(
                r#"{{"mode":"aim","target_keys":[[0,{},{},{}],[2,{},{},{}]],"lag_s":0}}"#,
                l.0, l.1, l.2, r.0, r.1, r.2
            )
            .as_bytes(),
        )
        .unwrap();
        let mut poses = vec![m.rest.clone(); 3];
        let report = look_at(&m, &roles, &mut poses, 30.0, &spec).unwrap().unwrap();
        for b in [3, 4] {
            assert!(poses[1][b].q.dot(m.rest[b].q).abs() > 0.999_999, "bone {b}");
        }
        assert!(poses[0][4].q.dot(m.rest[4].q).abs() < 0.999);
        // every frame reaches its aim, so no span is reported
        assert_eq!(report["off_spans"], J::Null, "{report:?}");
        assert_eq!(report["forward_source"], st("rest_derived"));
    }

    #[test]
    fn look_at_default_adds_the_turn_to_the_clip_head_and_lerps_key_points() {
        let m = mini_humanoid();
        let roles = RigRoles::resolve(&m);
        let h = m.world(&m.rest)[4].1;
        let head_yaw = |pose: &[Tr]| {
            let f = m.world(pose)[4].decomp().q.rot(V(0.0, 0.0, 1.0));
            f.0.atan2(f.2).to_degrees()
        };
        // the clip turns the head 20 deg; a target straight ahead of the chest asks for no turn
        let spec = |mode: &str| {
            let text = format!(
                r#"{{"target":[{},{},{}],"lag_s":0{mode}}}"#,
                h.0,
                h.1,
                h.2 + 2.0
            );
            parse(text.as_bytes()).unwrap()
        };
        let mut poses = vec![m.rest.clone(); 2];
        for p in &mut poses {
            p[4].q = axis(V::Y, 20.0);
        }
        let mut aimed = poses.clone();
        look_at(&m, &roles, &mut poses, 30.0, &spec("")).unwrap();
        assert!(
            (head_yaw(&poses[1]) - 20.0).abs() < 1e-6,
            "additive keeps the clip's turn"
        );
        look_at(&m, &roles, &mut aimed, 30.0, &spec(r#","mode":"aim""#)).unwrap();
        assert!(head_yaw(&aimed[1]).abs() < 1e-6, "aim faces the target");

        // between target_keys the target point moves linearly: halfway it is the keys' midpoint
        let (l, r) = (h + V(1.0, 0.0, 1.0), h + V(-3.0, 0.0, 3.0));
        let text = format!(
            r#"{{"target_keys":[[0,{},{},{}],[2,{},{},{}]],"lag_s":0}}"#,
            l.0, l.1, l.2, r.0, r.1, r.2
        );
        let mut poses = vec![m.rest.clone(); 3];
        let spec = parse(text.as_bytes()).unwrap();
        look_at(&m, &roles, &mut poses, 30.0, &spec).unwrap();
        let mid = (l + r) * 0.5 - h;
        let want = mid.0.atan2(mid.2).to_degrees();
        assert!((head_yaw(&poses[1]) - want).abs() < 1e-6, "{want}");
    }
}
