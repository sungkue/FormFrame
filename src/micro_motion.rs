use crate::{
    R,
    body::{Body, Src},
    fail,
    json::*,
    kinematics::{axis, range, turn, vec3, weight},
    math::*,
    model::{Model, World},
    pose_synth::turn_world_axes,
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

/// (lateral, forward): the label axes when names or nothing decide the front (same bits as before), else the frame's.
fn side_axes(body: &Body) -> (V, V) {
    match body.frame.src {
        Src::Names | Src::Default => body.legacy_axes(),
        Src::Override | Src::Hierarchy | Src::Geometry => (-body.frame.right, body.frame.front),
    }
}

pub fn apply_breathing(
    m: &Model,
    body: &Body,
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
    let (lateral, forward) = side_axes(body);
    let shoulders = body
        .arms
        .each_ref()
        .map(|a| a.as_ref().and_then(|l| l.girdle.or(l.upper)));

    for f in a..=b {
        let t = (f - a) as f64 / fps.max(1e-6);
        let phi = omega * t + phase_rad;
        let g = env[f];
        let val = w_breath(phi) * g;
        let sh_val = w_breath(phi - 0.35) * g;

        if let Some(&sp) = body.spine.first()
            && spine_deg.abs() > 1e-9
        {
            turn_world_axes(
                m,
                &mut poses[f],
                sp,
                lateral,
                V::Y,
                forward,
                V(spine_deg * val, 0.0, 0.0),
            );
        }
        if let Some(ch) = body.chest
            && chest_deg.abs() > 1e-9
        {
            turn_world_axes(
                m,
                &mut poses[f],
                ch,
                lateral,
                V::Y,
                forward,
                V(chest_deg * val, 0.0, 0.0),
            );
        }
        if shoulder_deg.abs() > 1e-9 {
            for (sh_opt, sign) in shoulders.into_iter().zip([1.0, -1.0]) {
                if let Some(sh) = sh_opt {
                    turn_world_axes(
                        m,
                        &mut poses[f],
                        sh,
                        lateral,
                        V::Y,
                        forward,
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
    body: &Body,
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

    let (lateral, forward) = side_axes(body);
    let shift_bone = body
        .pelvis
        .or(body.root)
        .unwrap_or_else(|| body.legacy_root(m));
    let torso_bones: Vec<usize> = [body.spine.first().copied(), body.chest]
        .into_iter()
        .flatten()
        .collect();

    for f in a..=b {
        let t = (f - a) as f64 / fps.max(1e-6);
        let phi = omega * t + phase_rad;
        let g = env[f];
        let world_shift = (lateral * (phi.sin() * pelvis_shift_m)
            + forward * ((2.0 * phi).sin() * fore_aft_m))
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
                    lateral,
                    V::Y,
                    forward,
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
    /// A bone of the clip's own rig, where the frame poses it.
    Bone(usize),
    Actor {
        model: Model,
        clip_idx: usize,
        bone: Option<usize>,
        offset: V,
    },
}

/// How a gaze turns the head (`look_at.mode`).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum LookMode {
    /// The eased yaw/pitch toward the target is added on top of the clip's neck and head rotation;
    /// target_keys positions are interpolated linearly.
    Additive,
    /// The head's rest-facing axis is turned onto the target from wherever the clip's head faces;
    /// between target_keys the direction from the head turns along the shortest arc.
    Aim,
}

impl LookTarget {
    /// Unit aim direction from `from` at frame `f` posed as `w` (zero when the target sits at `from`).
    fn aim(&self, f: usize, fps: f64, from: V, mode: LookMode, w: &World) -> V {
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
            Self::Bone(b) => w[*b].1,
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

/// The one gaze solve (clip-edit `look_at`, shot gaze): chest, neck and head turn about the base
/// bone's frame (chest, else spine[0], else pelvis, else the head's parent).
pub(crate) struct Gaze {
    pub head: usize,
    pub neck: Option<usize>,
    pub chest: Option<usize>,
    pub base: Option<usize>,
    /// The model's front and up at rest in the base bone's frame (model space without a base).
    pub local_fwd: V,
    pub local_up: V,
    /// The head-local axis that faces `forward` at rest.
    pub head_fwd: V,
    /// [chest, neck, head] parts of a turn; a missing chest or neck is 0 and the head takes the rest.
    pub shares: [f64; 3],
    pub forward: V,
    /// "caller", else the body frame's source.
    pub forward_src: &'static str,
}

impl Gaze {
    /// `forward` = the model's front at rest (None: the body frame's); the head's share is always
    /// 1 - chest - neck, as look_toward split it, so `shares[2]` only documents the full split.
    pub(crate) fn new(m: &Model, body: &Body, forward: Option<V>, shares: [f64; 3]) -> R<Gaze> {
        let head = body
            .head
            .or(body.neck.last().copied())
            .ok_or("look_at requires a head or neck bone")?;
        let neck = body.neck.first().copied().filter(|&n| n != head);
        let torso = body.chest.or(body.spine.first().copied());
        let chest = torso.filter(|&c| c != head && Some(c) != neck);
        let base = torso.or(body.pelvis).or(m.parent[head]);
        let (forward, forward_src) = match forward {
            Some(f) => (f, "caller"),
            None => (body.frame.front, body.frame.src.as_str()),
        };
        let rest = m.world(&m.rest);
        let (local_fwd, local_up) = match base {
            Some(b) => {
                let inv = rest[b].decomp().q.inv();
                (inv.rot(forward).unit(), inv.rot(V::Y).unit())
            }
            None => (forward, V::Y),
        };
        let s0 = if chest.is_some() { shares[0] } else { 0.0 };
        let s1 = if neck.is_some() { shares[1] } else { 0.0 };
        Ok(Gaze {
            head,
            neck,
            chest,
            base,
            local_fwd,
            local_up,
            head_fwd: rest[head].decomp().q.inv().rot(forward).unit(),
            shares: [s0, s1, 1.0 - s0 - s1],
            forward,
            forward_src,
        })
    }

    /// [fwd, lat, up] of the base frame in the posed world `w`.
    fn axes(&self, w: &World) -> [V; 3] {
        let (fwd, up) = match self.base {
            Some(b) => {
                let q = w[b].decomp().q;
                (q.rot(self.local_fwd).unit(), q.rot(self.local_up).unit())
            }
            None => (self.local_fwd, self.local_up),
        };
        [fwd, up.cross(fwd).unit(), up]
    }

    /// Where the head's rest-facing axis points in `w`, [yaw, pitch] in the frame `ax`.
    fn facing(&self, w: &World, ax: [V; 3]) -> [f64; 2] {
        yaw_pitch(
            w[self.head].decomp().q.rot(self.head_fwd),
            ax[0],
            ax[1],
            ax[2],
        )
    }

    /// [yaw, pitch] deg from the head to `target` (model space) in the base frame of `w`; None
    /// when the target sits at the head.
    pub(crate) fn want(&self, _m: &Model, w: &World, target: V) -> Option<[f64; 2]> {
        let [fwd, lat, up] = self.axes(w);
        let dir = (target - w[self.head].1).unit();
        (dir.len() >= 0.5 && lat.len() >= 0.5).then(|| yaw_pitch(dir, fwd, lat, up))
    }

    /// Turns toward `want` (base-frame deg) at weight `w`: Additive adds w x want split by the
    /// shares, Aim moves the head's facing w of the way from where it faces now. Returns the
    /// achieved facing.
    pub(crate) fn turn_to(
        &self,
        m: &Model,
        pose: &mut [Tr],
        want: [f64; 2],
        w: f64,
        mode: LookMode,
    ) -> [f64; 2] {
        let world = m.world(pose);
        let ax = self.axes(&world);
        let [s0, s1, s2] = self.shares;
        let parts = match mode {
            LookMode::Additive => [s0, s1, s2].map(|s| want.map(|x| x * w * s)),
            LookMode::Aim => {
                let cur = self.facing(&world, ax);
                let d = [wrap(want[0] - cur[0]), want[1] - cur[1]].map(|x| x * w);
                [
                    d.map(|x| x * s0),
                    d.map(|x| x * s1),
                    [cur[0] + d[0] * s2, cur[1] + d[1] * s2],
                ]
            }
        };
        self.turn_parts(m, pose, parts, mode);
        self.facing(&m.world(pose), ax)
    }

    /// Turns chest, neck and head by `parts` ([yaw, pitch] deg each) about the base frame of
    /// `pose` before the call, skipping a part without a bone or share. Aim places the head so its
    /// rest-facing axis points at the sum of the parts.
    pub(crate) fn turn_parts(
        &self,
        m: &Model,
        pose: &mut [Tr],
        parts: [[f64; 2]; 3],
        mode: LookMode,
    ) {
        let [fwd, lat, up] = self.axes(&m.world(pose));
        for (k, bone) in [self.chest, self.neck, Some(self.head)]
            .into_iter()
            .enumerate()
        {
            let aim_head = k == 2 && mode == LookMode::Aim;
            // turn() is not a bitwise no-op at zero, so a part with no share is skipped
            let Some(bone) = bone.filter(|_| aim_head || self.shares[k] > 0.0) else {
                continue;
            };
            let w = m.world(pose);
            let q = if aim_head {
                let sum = [0, 1].map(|i| parts[0][i] + parts[1][i] + parts[2][i]);
                let now = yaw_pitch(w[bone].decomp().q.rot(self.head_fwd), fwd, lat, up);
                axis(up, sum[0]) * axis(lat, sum[1] - now[1]) * axis(up, -now[0])
            } else {
                axis(up, parts[k][0]) * axis(lat, parts[k][1])
            };
            turn(m, pose, &w, bone, q.unit());
        }
    }
}

/// `deg` wrapped to [-180, 180).
fn wrap(deg: f64) -> f64 {
    (deg + 180.).rem_euclid(360.) - 180.
}

/// Spans of frames whose achieved aim is more than 0.5 deg off the wanted one, with the values of
/// each span's worst frame; rows are (frame, wanted, achieved, [yaw, pitch] limited) in frame order.
pub(crate) fn off_spans(rows: &[(usize, [f64; 2], [f64; 2], [bool; 2])]) -> Option<J> {
    let off = |r: &(usize, [f64; 2], [f64; 2], [bool; 2])| {
        wrap(r.1[0] - r.2[0]).abs().max((r.1[1] - r.2[1]).abs())
    };
    let tenth = |x: f64| J::Num((x * 10.).round() / 10.);
    let mut cols: [Vec<J>; 9] = Default::default();
    for span in rows.chunk_by(|x, y| (off(x) > 0.5) == (off(y) > 0.5)) {
        if off(&span[0]) <= 0.5 {
            continue;
        }
        let worst = span
            .iter()
            .max_by(|x, y| off(*x).total_cmp(&off(*y)))
            .unwrap();
        let limited = |k: usize| num(span.iter().filter(|r| r.3[k]).count());
        let values = [
            num(span[0].0),
            num(span[span.len() - 1].0),
            num(worst.0),
            tenth(worst.1[0]),
            tenth(worst.1[1]),
            tenth(worst.2[0]),
            tenth(worst.2[1]),
            limited(0),
            limited(1),
        ];
        for (col, v) in cols.iter_mut().zip(values) {
            col.push(v);
        }
    }
    if cols[0].is_empty() {
        return None;
    }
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
    Some(J::Obj(
        names
            .into_iter()
            .zip(cols)
            .map(|(k, c)| (k.to_string(), arr(c)))
            .collect(),
    ))
}

/// Turns neck and head toward the target through `Gaze` (`LookMode`), limited per frame to
/// max_yaw_deg / max_pitch_deg in the base frame. Returns the report: the facing axis used and the
/// frame spans where the achieved aim is off the wanted one.
pub(crate) fn look_at(m: &Model, body: &Body, poses: &mut [Vec<Tr>], fps: f64, spec: &J) -> R<J> {
    let forms = ["target", "target_keys", "target_actor", "target_bone"];
    if forms.iter().filter(|k| spec[**k] != J::Null).count() != 1 {
        return fail(
            "look_at requires exactly one of target, target_keys, target_actor, or target_bone",
        );
    }

    let tgt = if spec["target"] != J::Null {
        LookTarget::Static(vec3(&spec["target"])?)
    } else if spec["target_keys"] != J::Null {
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
    } else if spec["target_bone"] != J::Null {
        LookTarget::Bone(body.bone(m, spec["target_bone"].s()?, "look_at.target_bone")?)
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
    let forward = if spec["forward"] != J::Null {
        let v = vec3(&spec["forward"])?.unit();
        if v.len() < 0.5 {
            return fail("look_at.forward cannot be zero");
        }
        Some(v)
    } else {
        None
    };
    let gaze = Gaze::new(m, body, forward, [0.0, neck_share, 1.0 - neck_share])?;
    let [_, s_neck, s_head] = gaze.shares;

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
    // per frame: wanted and achieved [yaw, pitch] in the base frame, and which axis hit its limit
    let mut rows = Vec::with_capacity(b + 1 - a);

    for f in a..=b {
        let world = m.world(&poses[f]);
        let ax = gaze.axes(&world);
        let dir = tgt.aim(f, fps, world[gaze.head].1, mode, &world);
        let want = if dir.len() > 0.5 {
            yaw_pitch(dir, ax[0], ax[1], ax[2])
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
        let achieved = if eff <= 0.0 {
            gaze.facing(&world, ax)
        } else {
            let parts = match mode {
                LookMode::Additive => [
                    [0.0, 0.0],
                    [state_neck.0 * s_neck * eff, state_neck.1 * s_neck * eff],
                    [state_head.0 * s_head * eff, state_head.1 * s_head * eff],
                ],
                LookMode::Aim => {
                    // from where the head faces now; the parts sum to where it ends
                    let cur = gaze.facing(&world, ax);
                    let d = |s: (f64, f64)| [wrap(s.0 - cur[0]), s.1 - cur[1]];
                    let (dn, dh) = (d(state_neck), d(state_head));
                    [
                        [0.0, 0.0],
                        dn.map(|x| x * s_neck * eff),
                        [cur[0] + dh[0] * s_head * eff, cur[1] + dh[1] * s_head * eff],
                    ]
                }
            };
            gaze.turn_parts(m, &mut poses[f], parts, mode);
            gaze.facing(&m.world(&poses[f]), ax)
        };
        // below full weight the aim is partial by request, so such a frame is never off
        rows.push((f, want, if eff < 1.0 { want } else { achieved }, limited));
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
    let unit = |v: V| nums(v.a().map(|x| (x * 1e4).round() / 1e4));
    let mut report = obj([
        ("head_bone", st(&m.names[gaze.head])),
        ("forward", unit(gaze.forward)),
        ("forward_source", st(gaze.forward_src)),
        ("head_local_forward", unit(gaze.head_fwd)),
    ]);
    if let Some(spans) = off_spans(&rows) {
        report["off_spans"] = spans;
    }
    Ok(report)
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
                "forearm.L",
                "forearm.R",
                "hand.L",
                "hand.R",
            ]
            .map(String::from)
            .to_vec(),
            parent: vec![
                None,
                Some(0),
                Some(1),
                Some(2),
                Some(3),
                Some(2),
                Some(2),
                Some(5),
                Some(6),
                Some(7),
                Some(8),
            ],
            order: (0..11).collect(),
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
                Tr {
                    t: V(0.25, 0.0, 0.0),
                    ..Tr::default()
                },
                Tr {
                    t: V(-0.25, 0.0, 0.0),
                    ..Tr::default()
                },
                Tr {
                    t: V(0.25, 0.0, 0.0),
                    ..Tr::default()
                },
                Tr {
                    t: V(-0.25, 0.0, 0.0),
                    ..Tr::default()
                },
            ],
            meshes: vec![],
        }
    }

    #[test]
    fn loop_safe_breathing_and_delayed_look_at() {
        let m = mini_humanoid();
        let body = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
        let mut poses = vec![m.rest.clone(); 31];
        let spec = parse(br#"{"rate_hz":0.5,"chest_deg":4.0,"loop_safe":true}"#).unwrap();
        assert!(apply_breathing(&m, &body, &mut poses, 30.0, &spec).unwrap());
        assert!(poses[0][2].q.dot(poses[30][2].q).abs() > 0.999999);
        assert!(poses[7][2].q.dot(m.rest[2].q).abs() < 0.9999);

        let mut look_poses = vec![m.rest.clone(); 16];
        let look_spec = parse(
            br#"{"target_keys":[[0,0,1.62,2.0],[2,2.0,1.62,0.5]],"lag_s":0.25,"neck_share":0.5}"#,
        )
        .unwrap();
        look_at(&m, &body, &mut look_poses, 30.0, &look_spec).unwrap();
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
        let body = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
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
        let report = look_at(&m, &body, &mut poses, 30.0, &spec).unwrap();
        for b in [3, 4] {
            assert!(poses[1][b].q.dot(m.rest[b].q).abs() > 0.999_999, "bone {b}");
        }
        assert!(poses[0][4].q.dot(m.rest[4].q).abs() < 0.999);
        // every frame reaches its aim, so no span is reported
        assert_eq!(report["off_spans"], J::Null, "{report:?}");
        assert_eq!(report["forward_source"], st("names"));
    }

    #[test]
    fn look_at_default_adds_the_turn_to_the_clip_head_and_lerps_key_points() {
        let m = mini_humanoid();
        let body = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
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
        look_at(&m, &body, &mut poses, 30.0, &spec("")).unwrap();
        assert!(
            (head_yaw(&poses[1]) - 20.0).abs() < 1e-6,
            "additive keeps the clip's turn"
        );
        look_at(&m, &body, &mut aimed, 30.0, &spec(r#","mode":"aim""#)).unwrap();
        assert!(head_yaw(&aimed[1]).abs() < 1e-6, "aim faces the target");

        // between target_keys the target point moves linearly: halfway it is the keys' midpoint
        let (l, r) = (h + V(1.0, 0.0, 1.0), h + V(-3.0, 0.0, 3.0));
        let text = format!(
            r#"{{"target_keys":[[0,{},{},{}],[2,{},{},{}]],"lag_s":0}}"#,
            l.0, l.1, l.2, r.0, r.1, r.2
        );
        let mut poses = vec![m.rest.clone(); 3];
        let spec = parse(text.as_bytes()).unwrap();
        look_at(&m, &body, &mut poses, 30.0, &spec).unwrap();
        let mid = (l + r) * 0.5 - h;
        let want = mid.0.atan2(mid.2).to_degrees();
        assert!((head_yaw(&poses[1]) - want).abs() < 1e-6, "{want}");
    }

    #[test]
    fn gaze_turn_to_aims_exactly_and_adds_on_top_of_the_clip() {
        let m = mini_humanoid();
        let body = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
        let gaze = Gaze::new(&m, &body, None, [0.15, 0.35, 0.5]).unwrap();
        assert_eq!(gaze.shares, [0.15, 0.35, 0.5]);
        // the clip turns the head 20 deg toward the character's left (+X here)
        let mut clip = m.rest.clone();
        clip[4].q = axis(V::Y, 20.0);
        let mut aimed = clip.clone();
        let got = gaze.turn_to(&m, &mut aimed, [-30.0, 10.0], 1.0, LookMode::Aim);
        assert!(
            (got[0] + 30.0).abs() < 1e-6 && (got[1] - 10.0).abs() < 1e-6,
            "{got:?}"
        );
        let mut added = clip;
        let got = gaze.turn_to(&m, &mut added, [-30.0, 0.0], 1.0, LookMode::Additive);
        assert!(
            (got[0] + 10.0).abs() < 1e-6,
            "additive keeps the clip's 20 deg: {got:?}"
        );
    }
}
