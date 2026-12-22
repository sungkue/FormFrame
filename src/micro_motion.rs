use crate::{
    R,
    body::{Body, Limb, Plan, Src},
    fail,
    json::*,
    kinematics::{axis, ik, range, turn, vec3, weight},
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

/// What one torso bone does in a breath, measured once at rest.
struct Rib {
    bone: usize,
    /// Front travel (model units) per unit of the breath wave.
    gain: f64,
    /// Rest bounds of the skin this bone owns, along the axes of `Torso::local`.
    lo: [f64; 3],
    hi: [f64; 3],
}

/// One bone the breath places: the ribs in order, then the neck and head above them.
struct Joint {
    bone: usize,
    /// The nearest joint above it in the hierarchy, as an index into `Torso::joints`.
    up: Option<usize>,
    /// How readily it gives way to keep the bones their length: a rib does, the head hardly.
    give: f64,
}

/// The torso of a breathing body: the bones that travel along the body's own front, the branches
/// that hold their place and the shoulders that ride along.
struct Torso {
    ribs: Vec<Rib>,
    joints: Vec<Joint>,
    /// Other bones under the ribs whose subtree stays where it is (legs; on a quadruped also the
    /// front legs), with the index of the rib each hangs from.
    held: Vec<(usize, usize)>,
    /// Pelvis-to-neck length at rest: the size every gain and falloff scales with.
    len: f64,
    /// Out of the chest at rest: the front, on a quadruped the belly side.
    out: V,
    rest: World,
}

impl Torso {
    fn new(m: &Model, body: &Body, chest_deg: f64, spine_deg: f64) -> Option<Torso> {
        let rest = m.world(&m.rest);
        let mut bones = body.spine.clone();
        bones.extend(body.chest.filter(|c| !bones.contains(c)));
        let first = *bones.first()?;
        let bottom = body.pelvis.unwrap_or(first);
        let top = [body.neck.first().copied(), body.head, bones.last().copied()]
            .into_iter()
            .flatten()
            .find(|&t| t != bottom)?;
        let len = (rest[top].1 - rest[bottom].1).len();
        if len < 1e-9 {
            return None;
        }
        let quad = body.plan == Plan::Quadruped;
        let out = if quad {
            -body.frame.up
        } else {
            body.frame.front
        };
        // the belly gain fades into the chest gain up the spine; the levers put the default gains
        // at a sleeper's 10 mm or so on a 1.6 m body
        let belly = 1.2 * len * spine_deg.to_radians().sin();
        let chest = 0.6 * len * chest_deg.to_radians().sin();
        let n = body.spine.len();
        let mut torso = Torso {
            ribs: vec![],
            joints: vec![],
            held: vec![],
            len,
            out,
            rest,
        };
        for (k, &bone) in bones.iter().enumerate() {
            let u = if Some(bone) == body.chest {
                1.
            } else if body.chest.is_some() {
                k as f64 / n as f64
            } else {
                0.
            };
            // without skin: a box as deep as an average torso around the bone
            let mid = torso.local(torso.rest[bone].1).map(|x| x - 0.15 * len);
            torso.ribs.push(Rib {
                bone,
                gain: belly * (1. - u) + chest * u,
                lo: mid,
                hi: mid.map(|x| x + 0.3 * len),
            });
        }
        for (k, bounds) in torso.skin(m).into_iter().enumerate() {
            if let Some((lo, hi)) = bounds {
                torso.ribs[k].lo = lo;
                torso.ribs[k].hi = hi;
            }
        }
        let upper = |l: &Option<Limb>| l.as_ref().and_then(|l| l.girdle.or(l.upper));
        // the topmost bone of a branch below a rib, and that rib
        let branch = |bone: usize| {
            let mut at = bone;
            while let Some(p) = m.parent[at] {
                if let Some(k) = bones.iter().position(|&b| b == p) {
                    return (!bones.contains(&at)).then_some((at, k));
                }
                at = p;
            }
            None
        };
        let mut chain: Vec<(usize, f64)> = bones.iter().map(|&b| (b, 1.)).collect();
        for bone in body.neck.iter().copied().chain(body.head) {
            if let Some((top, _)) = branch(bone) {
                for b in [top, bone] {
                    if !chain.iter().any(|c| c.0 == b) {
                        chain.push((b, if Some(b) == body.head { 0.02 } else { 0.5 }));
                    }
                }
            }
        }
        torso.joints = chain
            .iter()
            .map(|&(bone, give)| Joint {
                bone,
                up: std::iter::successors(m.parent[bone], |&p| m.parent[p])
                    .find_map(|p| chain.iter().position(|c| c.0 == p)),
                give,
            })
            .collect();
        let mut held = vec![body.pelvis];
        held.extend(body.legs.iter().map(upper));
        if quad {
            held.extend(body.arms.iter().map(upper));
        }
        for at in held.into_iter().flatten().filter_map(branch) {
            if !torso.held.contains(&at) {
                torso.held.push(at);
            }
        }
        Some(torso)
    }

    /// A rest-space point along [out, across, along the body].
    fn local(&self, p: V) -> [f64; 3] {
        let across = if self.out.1.abs() > 0.5 {
            V(1., 0., 0.)
        } else {
            self.out.cross(V::Y)
        };
        [
            p.dot(self.out),
            p.dot(across),
            p.dot(self.out.cross(across)),
        ]
    }

    /// Rest bounds of the vertices each rib holds the largest weight of.
    fn skin(&self, m: &Model) -> Vec<Option<([f64; 3], [f64; 3])>> {
        let mut out: Vec<Option<([f64; 3], [f64; 3])>> = vec![None; self.ribs.len()];
        for mesh in &m.meshes {
            let owned: Vec<(usize, usize)> = mesh
                .weights
                .iter()
                .enumerate()
                .filter_map(|(v, ws)| {
                    let &(j, _) = ws.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
                    let bone = mesh.binds.get(j)?.0;
                    Some((v, self.ribs.iter().position(|r| r.bone == bone)?))
                })
                .collect();
            let pts = mesh.skin_indices(&self.rest, owned.iter().map(|o| o.0));
            for (p, (_, k)) in pts.into_iter().zip(owned) {
                let p = self.local(p);
                let (lo, hi) = out[k].get_or_insert((p, p));
                for i in 0..3 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
            }
        }
        out
    }

    /// Where each joint goes at breath `val`: the ribs along the body's own front as `w` poses it,
    /// the neck and head nowhere, then all of them as little off that as keeps every bone between
    /// them within `SLACK` of its length (a slanted spine would stretch by 1% and more).
    fn travel(&self, m: &Model, w: &World, val: f64) -> Vec<V> {
        const SLACK: f64 = 8e-4;
        let mut d = vec![V::default(); self.joints.len()];
        for (r, d) in self.ribs.iter().zip(&mut d) {
            let q = w[r.bone].decomp().q * self.rest[r.bone].decomp().q.inv();
            *d = q.rot(self.out) * (r.gain * val);
        }
        for _ in 0..80 {
            for (i, j) in self.joints.iter().enumerate() {
                // a rib with none above it hangs from its parent, which does not move
                let (at, give) = match (j.up, m.parent[j.bone]) {
                    (Some(k), _) => (w[self.joints[k].bone].1, self.joints[k].give),
                    (None, Some(p)) => (w[p].1, 0.),
                    (None, None) => continue,
                };
                let bone = w[j.bone].1 - at;
                let len = bone.len();
                let now = bone + d[i] - j.up.map_or(V::default(), |k| d[k]);
                let off = now.len() - len;
                let over = off - off.clamp(-SLACK * len, SLACK * len);
                if over == 0. {
                    continue;
                }
                let fix = now.unit() * (over / (j.give + give));
                d[i] = d[i] - fix * j.give;
                if let Some(k) = j.up {
                    d[k] = d[k] + fix * give;
                }
            }
        }
        d
    }

    /// How a hand at `p` moves with the torso it rests on: the whole travel on the belly or chest,
    /// nothing beside, behind or away from it. Between two ribs the one right under it counts most.
    fn carry(&self, w: &World, p: V, travel: &[V]) -> V {
        let (mut sum, mut total, mut most) = (V::default(), 0., 0f64);
        for (r, &d) in self.ribs.iter().zip(travel) {
            let x = self.local(self.rest[r.bone].pt(w[r.bone].inv_dir(p - w[r.bone].1)));
            let [ahead, a, b] =
                [0, 1, 2].map(|i| (r.lo[i] - x[i]).max(x[i] - r.hi[i]).max(0.) / self.len);
            let depth = (r.hi[0] - r.lo[0]).max(1e-9);
            let front = smoothstep(((x[0] - r.lo[0]) / depth - 0.5) * 2.);
            let away = ahead.hypot(a).hypot(b);
            let near = front * (1. - smoothstep((away - 0.1) / 0.2));
            let share = near / (a.hypot(b) + 0.02);
            sum = sum + d * share;
            total += share;
            most = most.max(near);
        }
        if total > 1e-9 {
            sum * (most / total)
        } else {
            V::default()
        }
    }
}

/// Raises the shoulder along `up` by `deg` of girdle swing, keeping the arm's own direction.
/// Without a girdle bone the upper arm rises as far as one reaching to it from `chest` would lift it.
fn lift_shoulder(m: &Model, pose: &mut [Tr], limb: &Limb, chest: Option<usize>, up: V, deg: f64) {
    let Some(upper) = limb.upper else {
        return;
    };
    let w = m.world(pose);
    let Some(girdle) = limb.girdle else {
        if let Some(c) = chest {
            let bar = w[upper].1 - w[c].1;
            let d = up * ((bar - up * bar.dot(up)).len() * deg.to_radians().sin());
            pose[upper].t = pose[upper].t + m.parent[upper].map_or(d, |p| w[p].inv_dir(d));
        }
        return;
    };
    let bar = w[upper].1 - w[girdle].1;
    let hinge = bar.cross(up);
    if hinge.len() < 1e-9 {
        return;
    }
    let q = axis(hinge.unit(), deg);
    turn(m, pose, &w, girdle, q);
    let w = m.world(pose);
    turn(m, pose, &w, upper, q.inv());
}

/// How far the elbow of the arm posed as `w` can take up a change of length: 0 for a straight arm,
/// where a millimetre would snap it open, 1 from a 40 degree bend.
fn elbow_play(w: &World, chain: [usize; 3]) -> f64 {
    let [s, e, h] = chain.map(|i| w[i].1);
    let bend = (e - s).unit().dot((h - e).unit()).clamp(-1., 1.).acos();
    smoothstep((bend.to_degrees() - 10.) / 30.)
}

/// How much of the shoulder's rise the arm allows: all of it when the elbow takes it up or the arm
/// hangs free, none when a straight arm would drag a resting hand along.
fn lift_play(w: &World, chain: [usize; 3]) -> f64 {
    let hang = -(w[chain[2]].1 - w[chain[0]].1).unit().1;
    elbow_play(w, chain).max(smoothstep((hang - 0.5) / 0.4))
}

/// Brings the arm's end back to `goal` after its shoulder moved. The arm swings from the shoulder;
/// the elbow makes up the rest as far as it has play.
fn hold_hand(m: &Model, pose: &mut [Tr], chain: [usize; 3], goal: V) {
    let w = m.world(pose);
    let (s, h) = (w[chain[0]].1, w[chain[2]].1);
    let to = goal - s;
    if (goal - h).len() < 1e-12 || to.len() < 1e-9 {
        return;
    }
    let reach = (h - s).len();
    let dist = reach + (to.len() - reach) * elbow_play(&w, chain);
    ik(m, pose, chain, s + to.unit() * dist, V::Y, false);
}

/// Breath on top of the clip: the belly (`spine_deg`) and chest (`chest_deg`) travel along the
/// body's own front wherever it points, the head and legs keep their place, the shoulders
/// ride the chest and rise (`shoulder_deg`), and the hands stay where the clip put them unless they
/// rest on the torso. False when the rig has no torso bone.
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
    let chest_deg = opt_range(spec, "chest_deg", 2.2, 0.0, 90.0)?;
    let spine_deg = opt_range(spec, "spine_deg", 1.0, 0.0, 90.0)?;
    let shoulder_deg = opt_range(spec, "shoulder_deg", 1.8, 0.0, 90.0)?;
    let phase_rad = spec["phase_rad"].opt_f(0.0)?;
    let loop_safe = spec["loop_safe"] == J::Bool(true);
    let dur = (b.saturating_sub(a)) as f64 / fps.max(1e-6);
    let omega = loop_omega(rate_hz, dur, loop_safe);
    let Some(torso) = Torso::new(m, body, chest_deg, spine_deg) else {
        return Ok(false);
    };
    let w_breath = |phi: f64| 0.5 * phi.sin() - 0.12 * (2.0 * phi).sin();
    let quad = body.plan == Plan::Quadruped;
    let shift = |pose: &mut [Tr], w: &World, bone: usize, d: V| {
        pose[bone].t = pose[bone].t + m.parent[bone].map_or(d, |p| w[p].inv_dir(d));
    };

    for f in a..=b {
        let t = (f - a) as f64 / fps.max(1e-6);
        let phi = omega * t + phase_rad;
        let val = w_breath(phi) * env[f];
        let sh_val = w_breath(phi - 0.35) * env[f];
        let pose = &mut poses[f];
        let w = m.world(pose);
        let travel = torso.travel(m, &w, val);
        for (j, &d) in torso.joints.iter().zip(&travel) {
            shift(
                pose,
                &w,
                j.bone,
                d - j.up.map_or(V::default(), |k| travel[k]),
            );
        }
        for &(bone, k) in &torso.held {
            shift(pose, &w, bone, -travel[k]);
        }
        if quad {
            continue;
        }
        let up = body
            .chest
            .map_or(body.frame.up, |c| body.carried(m, &w, c)[2]);
        for limb in body.arms.iter().flatten() {
            let play = limb.chain().map_or(1., |c| lift_play(&w, c));
            lift_shoulder(m, pose, limb, body.chest, up, shoulder_deg * sh_val * play);
            if let Some(chain) = limb.chain() {
                let hand = w[limb.end].1;
                hold_hand(m, pose, chain, hand + torso.carry(&w, hand, &travel));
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
    /// 1 - chest - neck, as the shot look_at always split it, so `shares[2]` only documents the full split.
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

type AimRow = (usize, [f64; 2], [f64; 2], [bool; 2]);

/// Spans of frames whose achieved aim is more than 0.5 deg off the wanted one, with the values of
/// each span's worst frame; rows are (frame, wanted, achieved, [yaw, pitch] limited) in frame order.
pub(crate) fn off_spans(rows: &[AimRow]) -> Option<J> {
    let off = |r: &AimRow| wrap(r.1[0] - r.2[0]).abs().max((r.1[1] - r.2[1]).abs());
    let tenth = |x: f64| J::Num((x * 10.).round() / 10.);
    let mut cols: [Vec<J>; 9] = Default::default();
    for span in rows.chunk_by(|x, y| (off(x) > 0.5) == (off(y) > 0.5)) {
        if off(&span[0]) <= 0.5 {
            continue;
        }
        let worst = span
            .iter()
            .max_by(|x, y| off(x).total_cmp(&off(y)))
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
            .or_else(|| Model::parse_bone_index(cname))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;
    use crate::model::Mesh;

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
        let chest = |f: usize| m.world(&poses[f])[2].1;
        assert!((chest(0) - chest(30)).len() < 1e-6);
        assert!((chest(7) - m.world(&m.rest)[2].1).2 > 0.003);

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

    /// A 1.6 m skinned biped (rigid boxes) facing `front` (+-Z), named by one of two conventions.
    fn sleeper(unreal: bool, front: f64) -> Model {
        // (Blender name, Unreal name, parent, world position, box lo, box hi) for a +Z facing body
        type Part = (&'static str, &'static str, usize, V, V, V);
        let o = V::default();
        #[rustfmt::skip]
        let central: [Part; 7] = [
            ("root", "root", usize::MAX, o, o, o),
            ("hips", "pelvis", 0, V(0., 0.88, 0.), V(-0.16, 0.80, -0.1), V(0.16, 0.96, 0.1)),
            ("spine", "spine_01", 1, V(0., 0.98, 0.02), V(-0.14, 0.96, -0.1), V(0.14, 1.10, 0.1)),
            ("chest", "spine_02", 2, V(0., 1.12, 0.01), V(-0.16, 1.10, -0.1), V(0.16, 1.32, 0.12)),
            ("neck", "neck_01", 3, V(0., 1.33, -0.02), V(-0.05, 1.32, -0.05), V(0.05, 1.40, 0.05)),
            ("head", "head", 4, V(0., 1.40, 0.01), V(-0.09, 1.40, -0.1), V(0.09, 1.60, 0.1)),
            ("hair", "hair", 5, V(0., 1.55, -0.1), V(-0.03, 1.3, -0.14), V(0.03, 1.55, -0.1)),
        ];
        #[rustfmt::skip]
        let sided: [Part; 7] = [
            ("shoulder", "clavicle", 3, V(0.03, 1.29, 0.), V(0.03, 1.28, -0.03), V(0.16, 1.32, 0.03)),
            ("upper_arm", "upperarm", 7, V(0.17, 1.29, 0.), V(0.17, 1.25, -0.04), V(0.42, 1.33, 0.04)),
            ("forearm", "lowerarm", 8, V(0.42, 1.29, 0.), V(0.42, 1.26, -0.03), V(0.65, 1.32, 0.03)),
            ("hand", "hand", 9, V(0.65, 1.29, 0.), V(0.65, 1.27, -0.04), V(0.80, 1.31, 0.04)),
            ("thigh", "thigh", 1, V(0.09, 0.85, 0.), V(0.02, 0.45, -0.07), V(0.16, 0.85, 0.07)),
            ("shin", "calf", 11, V(0.09, 0.45, 0.), V(0.04, 0.08, -0.05), V(0.14, 0.45, 0.05)),
            ("foot", "foot", 12, V(0.09, 0.08, 0.), V(0.04, 0.0, -0.05), V(0.14, 0.08, 0.18)),
        ];
        let mut parts: Vec<(String, usize, V, V, V)> = central
            .iter()
            .map(|p| {
                (
                    if unreal { p.1 } else { p.0 }.to_string(),
                    p.2,
                    p.3,
                    p.4,
                    p.5,
                )
            })
            .collect();
        // the left side is +X on a body facing +Z
        for (s, x) in [(0, 1.), (1, -1.)] {
            for p in &sided {
                let name = if unreal {
                    format!("{}_{}", p.1, ["l", "r"][s])
                } else {
                    format!("{}.{}", p.0, ["L", "R"][s])
                };
                let parent = if p.2 < 7 { p.2 } else { p.2 + 7 * s };
                let side = |v: V| V(v.0 * x, v.1, v.2);
                parts.push((name, parent, side(p.3), side(p.4), side(p.5)));
            }
        }
        // facing -Z is the same body turned half round
        let turned = |v: V| V(v.0 * front, v.1, v.2 * front);
        let world: Vec<V> = parts.iter().map(|p| turned(p.2)).collect();
        let parent: Vec<Option<usize>> = parts
            .iter()
            .map(|p| (p.1 != usize::MAX).then_some(p.1))
            .collect();
        // bones carry rest rotations of their own, so no local axis is the body's front
        let own: Vec<Q> = (0..parts.len())
            .map(|i| Q::from_euler_zyx_deg(V(i as f64 * 17., i as f64 * -31., 90.)))
            .collect();
        let globals: Vec<M> = world
            .iter()
            .zip(&own)
            .map(|(&t, &q)| {
                Tr {
                    t,
                    q,
                    ..Tr::default()
                }
                .mat()
            })
            .collect();
        let rest: Vec<Tr> = (0..parts.len())
            .map(|i| {
                let p = parent[i].map_or(Tr::default().mat(), |p| globals[p]);
                Tr {
                    t: p.inv_dir(globals[i].1 - p.1),
                    q: (p.decomp().q.inv() * own[i]).unit(),
                    ..Tr::default()
                }
            })
            .collect();
        let binds = globals
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let q = own[i].inv();
                (
                    i,
                    Tr {
                        t: -q.rot(g.1),
                        q,
                        ..Tr::default()
                    }
                    .mat(),
                )
            })
            .collect();
        let (mut verts, mut weights) = (vec![], vec![]);
        for (i, p) in parts.iter().enumerate().skip(1) {
            for c in 0..8 {
                let pick = |k: usize, a: f64, b: f64| if c >> k & 1 == 0 { a } else { b };
                verts.push(turned(V(
                    pick(0, p.3.0, p.4.0),
                    pick(1, p.3.1, p.4.1),
                    pick(2, p.3.2, p.4.2),
                )));
                weights.push(vec![(i, 1.)]);
            }
        }
        Model {
            names: parts.iter().map(|p| p.0.clone()).collect(),
            order: (0..parts.len()).collect(),
            parent,
            rest,
            meshes: vec![Mesh {
                targets: vec![],
                defaults: vec![],
                material: None,
                double_sided: false,
                uv: vec![],
                node: 0,
                normals: vec![V::Y; verts.len()],
                colors: vec![],
                shell_mask: vec![],
                triangles: vec![],
                verts,
                weights,
                binds,
            }],
            ..mini_humanoid()
        }
    }

    /// The breath moves the chest and belly front along the body's own front, nothing sideways,
    /// and leaves the head, legs and a hand lying beside the body alone, in every pose of the body.
    #[test]
    fn breathing_raises_the_chest_along_the_bodys_own_front_in_every_pose() {
        for (unreal, front) in [(false, 1.), (true, -1.)] {
            let m = sleeper(unreal, front);
            let body = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
            assert_eq!(body.chest, Some(3), "{:?}", body.summary(&m));
            assert!((body.frame.front - V(0., 0., front)).len() < 1e-9);
            // upright, supine (front up), lying on a side (front level), on the stomach
            let poses = [
                Q::default(),
                Q::arc(V(0., 0., front), V::Y),
                axis(V(0., 0., 1.), 90.),
                Q::arc(V(0., 0., front), -V::Y),
            ];
            for (k, &q) in poses.iter().enumerate() {
                let mut pose = m.rest.clone();
                pose[0].q = (q * pose[0].q).unit();
                // left elbow bent 90 deg with the hand beside the body, right hand on the belly
                let [l, r] = [0, 1].map(|s| body.arms[s].as_ref().unwrap().chain().unwrap());
                let left = q.rot(V(front, 0., 0.));
                let (out, up) = (q.rot(V(0., 0., front)), q.rot(V::Y));
                let hand_l = left * 0.36 + up * 1.06 - out * 0.08;
                let hand_r = left * -0.03 + up * 1.06 + out * 0.13;
                ik(&m, &mut pose, l, hand_l, left - out, true);
                ik(&m, &mut pose, r, hand_r, -left, true);
                let mut frames = vec![pose; 61];
                let spec = parse(br#"{"rate_hz":0.5,"loop_safe":true}"#).unwrap();
                assert!(apply_breathing(&m, &body, &mut frames, 30., &spec).unwrap());
                let skins: Vec<Vec<V>> = frames
                    .iter()
                    .map(|p| m.meshes[0].skin(&m.world(p)))
                    .collect();
                // trough-to-peak travel of a bone's box corners along an axis, largest corner
                let travel = |bone: usize, ax: V| {
                    ((bone - 1) * 8..bone * 8)
                        .map(|v| {
                            let x = skins.iter().map(|s| s[v].dot(ax));
                            let (lo, hi) = x.fold((f64::INFINITY, f64::NEG_INFINITY), |a, x| {
                                (a.0.min(x), a.1.max(x))
                            });
                            (hi - lo) * 1e3
                        })
                        .fold(0., f64::max)
                };
                let any = |bone: usize| {
                    [left, up, out]
                        .map(|a| travel(bone, a))
                        .into_iter()
                        .fold(0., f64::max)
                };
                let what = format!("unreal {unreal} pose {k}");
                for bone in [2, 3] {
                    let t = travel(bone, out);
                    assert!((5. ..=12.).contains(&t), "{what}: {bone} rises {t} mm");
                    let (side, along) = (travel(bone, left), travel(bone, up));
                    assert!(side < 1e-6, "{what}: {bone} slides {side} mm");
                    assert!(along < 0.2 * t, "{what}: {bone} slides {along} mm up");
                }
                for bone in [5, 6] {
                    assert!(any(bone) < 0.7, "{what}: head moves {}", any(bone));
                }
                // the bones keep their length to 0.1%, score's warning line
                for f in &frames {
                    let (w, r) = (m.world(f), m.world(&m.rest));
                    for (i, p) in (1..m.names.len()).filter_map(|i| Some((i, m.parent[i]?))) {
                        let len = (r[i].1 - r[p].1).len();
                        let now = (w[i].1 - w[p].1).len();
                        assert!(
                            (now / len - 1.).abs() < 1e-3,
                            "{what}: {} stretches",
                            m.names[i]
                        );
                    }
                }
                // pelvis, both legs, the planted left hand
                for bone in [1, 11, 12, 13, 18, 19, 20, l[2]] {
                    assert!(
                        any(bone) < 1e-6,
                        "{what}: {} moves {}",
                        m.names[bone],
                        any(bone)
                    );
                }
                // the hand on the belly keeps its place on it
                let gap = |f: usize| {
                    let w = m.world(&frames[f]);
                    (w[r[2]].1 - w[2].1).dot(out)
                };
                let slip = (0..61)
                    .map(|f| (gap(f) - gap(0)).abs() * 1e3)
                    .fold(0., f64::max);
                assert!(travel(r[2], out) > 5., "{what}: hand {}", travel(r[2], out));
                assert!(slip < 0.5, "{what}: hand slips {slip} mm");
            }
        }
    }

    /// A straight arm cannot take up the shoulder's rise: lying, its hand holds its place and the
    /// shoulder does not rise; hanging from an upright body, the whole arm rises with it.
    #[test]
    fn breathing_lifts_a_hanging_arm_but_drags_no_straight_arm_that_lies() {
        let m = sleeper(false, 1.);
        let body = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
        let chain = body.arms[0].as_ref().unwrap().chain().unwrap();
        for lying in [false, true] {
            let q = if lying {
                Q::arc(V(0., 0., 1.), V::Y)
            } else {
                Q::default()
            };
            let mut pose = m.rest.clone();
            pose[0].q = q * pose[0].q;
            let shoulder = m.world(&pose)[chain[0]].1;
            ik(
                &m,
                &mut pose,
                chain,
                shoulder - q.rot(V::Y),
                q.rot(V(1., 0., 0.)),
                true,
            );
            let mut frames = vec![pose; 61];
            let spec = parse(br#"{"rate_hz":0.5,"loop_safe":true}"#).unwrap();
            apply_breathing(&m, &body, &mut frames, 30., &spec).unwrap();
            let hand: Vec<V> = frames.iter().map(|p| m.world(p)[chain[2]].1).collect();
            let moved = hand
                .iter()
                .map(|&h| (h - hand[0]).len() * 1e3)
                .fold(0., f64::max);
            if lying {
                assert!(moved < 0.5, "{moved}");
            } else {
                assert!((1. ..4.).contains(&moved), "{moved}");
            }
        }
    }

    /// On four legs the chest and belly swell toward the ground; head and all four feet stay.
    #[test]
    fn breathing_lowers_a_quadrupeds_belly_and_keeps_its_feet() {
        let m = crate::body::tests::quad();
        let body = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
        assert_eq!(body.plan, Plan::Quadruped);
        let mut frames = vec![m.rest.clone(); 61];
        let spec = parse(br#"{"rate_hz":0.5,"loop_safe":true}"#).unwrap();
        assert!(apply_breathing(&m, &body, &mut frames, 30., &spec).unwrap());
        let travel = |bone: usize| {
            let p: Vec<V> = frames.iter().map(|p| m.world(p)[bone].1).collect();
            let along = |ax: V| {
                let x = p.iter().map(|p| p.dot(ax));
                let (lo, hi) = x.fold((f64::INFINITY, f64::NEG_INFINITY), |a, x| {
                    (a.0.min(x), a.1.max(x))
                });
                (hi - lo) * 1e3
            };
            [along(V(1., 0., 0.)), along(V::Y), along(V(0., 0., 1.))]
        };
        let [x, y, z] = travel(body.chest.unwrap());
        assert!(y > 3. && x < 1e-6 && z < 0.3 * y, "{x} {y} {z}");
        for bone in body.contact_bones() {
            assert!(travel(bone).iter().all(|&t| t < 1e-6), "{}", m.names[bone]);
        }
        let head = travel(body.head.unwrap());
        assert!(head.iter().all(|&t| t < 0.7), "{head:?}");
    }

    #[test]
    fn breathing_gains_scale_the_travel_and_zero_gains_change_nothing() {
        let m = sleeper(false, 1.);
        let body = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
        let run = |spec: &str| {
            let mut frames = vec![m.rest.clone(); 61];
            let spec = parse(spec.as_bytes()).unwrap();
            apply_breathing(&m, &body, &mut frames, 30., &spec).unwrap();
            frames
        };
        let chest = |f: &[Vec<Tr>]| {
            let z = f.iter().map(|p| m.world(p)[3].1.2);
            let (lo, hi) = z.fold((f64::INFINITY, f64::NEG_INFINITY), |a, x| {
                (a.0.min(x), a.1.max(x))
            });
            hi - lo
        };
        let one = chest(&run(r#"{"rate_hz":0.5,"chest_deg":2}"#));
        let three = chest(&run(r#"{"rate_hz":0.5,"chest_deg":6}"#));
        assert!((three / one - 3.).abs() < 0.3, "{one} {three}");
        let still = run(r#"{"rate_hz":0.5,"chest_deg":0,"spine_deg":0,"shoulder_deg":0}"#);
        for (p, r) in still.iter().flatten().zip(m.rest.iter().cycle()) {
            assert!((p.t - r.t).len() < 1e-12 && p.q.dot(r.q).abs() > 1. - 1e-12);
        }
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
