use crate::{
    R,
    body::{Body, turn_q},
    fail,
    json::*,
    kinematics::{ReachMiss, axis, ik, pole_local, reach_deficit, turn, vec3, weight},
    math::*,
    model::{Model, World, side},
    timeline::{ease_open, smoothstep},
};
use std::{collections::BTreeSet, f64::consts::PI};

fn normal(s: &str) -> String {
    s.to_ascii_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

/// Name words a limb chain's upper, lower and end bone are picked by (`RigRoles::resolve`).
const ARM_WORDS: [&[&str]; 3] = [
    &["upperarm", "frontupper", "foreleg", "shoulder", "arm"],
    &["forearm", "lowerarm", "frontshin", "elbow"],
    &["hand", "wrist", "frontpaw", "paw"],
];
const LEG_WORDS: [&[&str]; 3] = [
    &["thigh", "upleg", "upperleg", "hindupper"],
    &["shin", "calf", "lowerleg", "hindshin", "knee"],
    &["foot", "ankle", "hindpaw", "paw"],
];

pub fn eval_action_curve(spec: &J, u: f64) -> R<f64> {
    if !(0.0..=1.0).contains(&u) {
        return fail("invalid action curve phase");
    }
    if *spec == J::Null {
        return Ok(u);
    }
    let (preset, amount) = if let Ok(s) = spec.s() {
        (s, None)
    } else if spec.items().is_ok() {
        // a pose curve: Bezier y outside 0..1 overshoots the key
        return ease_open(spec, u);
    } else {
        let p = spec["preset"].s()?;
        let amt = if spec["amount"] == J::Null {
            None
        } else {
            Some(spec["amount"].f()?)
        };
        (p, amt)
    };
    match preset {
        "anticipation" => {
            let a = amount.unwrap_or(0.18);
            let base = smoothstep(u);
            let pull = -a * (PI * u).sin() * (1.0 - u).powi(2) * 3.2;
            Ok(base + pull)
        }
        "overshoot" => {
            let a = amount.unwrap_or(0.18);
            let base = smoothstep(u);
            let over = a * (PI * u).sin() * u.powi(2) * 3.2;
            Ok(base + over)
        }
        "settle" => {
            let a = amount.unwrap_or(0.25);
            let base = smoothstep(u);
            let osc = a * (-4.0 * u).exp() * (2.5 * PI * u).sin() * (1.0 - u);
            Ok(base + osc)
        }
        // linear, hold/step, ease/smoothstep, ease_in/out/in_out: the curves every key array shares
        other => crate::keys::curve(&st(other), u)
            .map_err(|_| format!("unknown action curve '{other}'").into()),
    }
}

pub fn slerp_unclamped(a: Q, b: Q, s: f64) -> Q {
    let mut dq = (a.inv() * b).unit();
    if dq.1 < 0.0 {
        dq = Q(-dq.0, -dq.1);
    }
    let sin_h = dq.0.len();
    let angle = 2.0 * sin_h.atan2(dq.1);
    if sin_h < 1e-12 || angle.abs() < 1e-10 {
        return a.unit();
    }
    let ax = dq.0 * (1.0 / sin_h);
    let (sh, ch) = (0.5 * angle * s).sin_cos();
    (a * Q(ax * sh, ch)).unit()
}

/// The torso and head picks and rest forward of shot `actors[].look_at` (R3-03 moves it to `Body`).
pub struct RigRoles {
    pub pelvis: Option<usize>,
    pub spine: Option<usize>,
    pub chest: Option<usize>,
    pub neck: Option<usize>,
    pub head: Option<usize>,
    pub forward: V,
}

impl RigRoles {
    pub fn resolve(m: &Model) -> Self {
        let rest = m.world(&m.rest);
        let skinned: BTreeSet<usize> = m
            .meshes
            .iter()
            .flat_map(|mesh| mesh.binds.iter().map(|p| p.0))
            .collect();
        let ids: BTreeSet<usize> = if skinned.is_empty() {
            (0..m.names.len()).collect()
        } else {
            skinned
        };

        let is_helper = |name: &str| {
            let n = normal(name);
            ["twist", "helper", "rollbone", "roll"]
                .iter()
                .any(|k| n.contains(k))
        };

        let is_descendant = |anc: usize, child: usize| -> bool {
            anc != child
                && std::iter::successors(m.parent[child], |&p| m.parent[p]).any(|p| p == anc)
        };

        let pick = |aliases: &[&str], hand: Option<bool>, anc: Option<usize>| -> Option<usize> {
            let mut best: Option<(usize, usize, usize)> = None;
            for &i in &ids {
                if is_helper(&m.names[i]) {
                    continue;
                }
                if hand.is_some() && side(&m.names[i]) != hand {
                    continue;
                }
                if hand.is_none() && side(&m.names[i]).is_some() {
                    continue;
                }
                if let Some(a) = anc
                    && !is_descendant(a, i)
                {
                    continue;
                }
                let n = normal(&m.names[i]).replace("left", "").replace("right", "");
                let rank = aliases.iter().position(|&k| {
                    n == k
                        || n == format!("{k}l")
                        || n == format!("{k}r")
                        || (k.len() >= 4 && n.contains(k))
                });
                if let Some(r) = rank {
                    let cand = (r, n.len(), i);
                    if best.is_none_or(|b| cand < b) {
                        best = Some(cand);
                    }
                }
            }
            best.map(|x| x.2)
        };

        let pelvis = pick(&["pelvis", "hips", "pelv", "hip"], None, None);
        let chest = pick(&["chest", "upperchest", "thorax", "spine2"], None, None);
        let spine = pick(&["spine", "spine1", "waist", "abdomen"], None, None)
            .filter(|&i| Some(i) != chest);
        let neck = pick(&["neck"], None, None);
        let head = pick(&["head", "skull"], None, None);

        // the upper bone of a limb whose lower and end bones also resolve under it
        let upper = |left: bool, words: [&[&str]; 3]| {
            let top = pick(words[0], Some(left), None)?;
            let lower = pick(words[1], Some(left), Some(top))?;
            pick(words[2], Some(left), Some(lower)).map(|_| top)
        };

        let mut lateral = V::default();
        for pair in [
            (upper(true, ARM_WORDS), upper(false, ARM_WORDS)),
            (upper(true, LEG_WORDS), upper(false, LEG_WORDS)),
        ] {
            if let (Some(l), Some(r)) = pair {
                let d = rest[l].1 - rest[r].1;
                let flat = V(d.0, 0.0, d.2);
                if flat.len() > 1e-4 {
                    lateral = flat.unit();
                    break;
                }
            }
        }
        if lateral.len() < 0.9 {
            lateral = V(1.0, 0.0, 0.0);
        }

        Self {
            pelvis,
            spine,
            chest,
            neck,
            head,
            forward: lateral.cross(V::Y).unit(),
        }
    }
}

#[derive(Clone)]
struct IkGoalSpec {
    bones: [usize; 3],
    goal: V,
    tip_offset: V,
    pole: V,
    pole_parent: Option<usize>,
    weight: f64,
}

/// Solves `g` in place and returns how far its goal lay out of the chain's reach (0 at weight 0).
fn solve_ik_goal(m: &Model, pose: &mut [Tr], g: &IkGoalSpec) -> f64 {
    if g.weight <= 0.0 {
        return 0.;
    }
    let [a, b, c] = g.bones;
    let w0 = m.world(pose);
    let pole = g
        .pole_parent
        .map_or(g.pole, |pi| w0[pi].decomp().q.rot(g.pole));
    let prev = [pose[a].q, pose[b].q, pose[c].q];

    let clamp_goal = |w: &World, raw_goal: V| -> V {
        let reach = (w[b].1 - w[a].1).len() + (w[c].1 - w[b].1).len();
        let d = raw_goal - w[a].1;
        let soft = reach * 0.001;
        let start = reach - soft;
        if d.len() > start && soft > 0.0 {
            w[a].1 + d.unit() * (start + soft * (1.0 - (-(d.len() - start) / soft).exp()))
        } else {
            raw_goal
        }
    };

    // the soft clamp keeps the solved chain just inside reach, so judge the goal before it
    let mut deficit = reach_deficit(w0[a].1, w0[b].1, w0[c].1, g.goal);
    if g.tip_offset.len() <= 1e-8 {
        let target = clamp_goal(&w0, g.goal);
        ik(m, pose, g.bones, target, pole, true);
    } else {
        for _ in 0..4 {
            let w = m.world(pose);
            let cur_tip = w[c].pt(g.tip_offset);
            let raw = g.goal - (cur_tip - w[c].1);
            deficit = reach_deficit(w[a].1, w[b].1, w[c].1, raw);
            let wrist_goal = clamp_goal(&w, raw);
            ik(m, pose, g.bones, wrist_goal, pole, true);
            let w2 = m.world(pose);
            let tip_dir = w2[c].pt(g.tip_offset) - w2[c].1;
            let want_dir = g.goal - w2[c].1;
            if tip_dir.len() > 1e-6 && want_dir.len() > 1e-6 {
                let dq = Q::default().slerp(Q::arc(tip_dir, want_dir), 0.5);
                turn(m, pose, &w2, c, dq);
            }
        }
    }

    for (&id, old_q) in g.bones.iter().zip(prev) {
        pose[id].q = old_q.slerp(pose[id].q, g.weight);
    }
    deficit
}

/// One `keyposes[].ik` goal posed on `pose`; `moved` is its `move_m` in model units; `path` is
/// its request path.
fn parse_ik_spec(
    m: &Model,
    body: &Body,
    rest_world: &World,
    pose: &[Tr],
    moved: Option<V>,
    spec: &J,
    path: &str,
) -> R<IkGoalSpec> {
    let bones = if let Ok(chain_name) = spec["chain"].s() {
        if spec["bones"] != J::Null {
            return fail("specify IK chain or bones once");
        }
        body.chain(m, chain_name, &format!("{path}.chain"))?
    } else {
        let ids = spec["bones"]
            .items()?
            .iter()
            .map(|v| m.id(v.s()?))
            .collect::<R<Vec<_>>>()?;
        let arr: [usize; 3] = ids.try_into().map_err(|_| "IK bones requires 3 joints")?;
        if m.parent[arr[2]] != Some(arr[1]) || m.parent[arr[1]] != Some(arr[0]) {
            return fail("IK bones must form a parent-child chain");
        }
        arr
    };

    let forms = usize::from(spec["target"] != J::Null)
        + usize::from(spec["offset"] != J::Null)
        + usize::from(moved.is_some());
    if forms != 1 {
        return fail(&format!(
            "{path}: keypose ik requires exactly one of target, offset or move_m"
        ));
    }
    let tip_offset = vec3(&spec["tip_offset"])?;
    let goal = match moved {
        Some(d) => m.world(pose)[bones[2]].pt(tip_offset) + d,
        None if spec["target"] != J::Null => vec3(&spec["target"])?,
        None => rest_world[bones[2]].pt(tip_offset) + vec3(&spec["offset"])?,
    };

    let local_pole = pole_local(spec)?;
    let pole_parent = m.parent[bones[0]].filter(|_| local_pole);
    let pole = if spec["pole"] != J::Null {
        let p = vec3(&spec["pole"])?;
        pole_parent.map_or(p, |pi| rest_world[pi].decomp().q.inv().rot(p))
    } else {
        let is_leg = body.legs.iter().flatten().any(|l| l.chain() == Some(bones))
            || normal(&m.names[bones[0]]).contains("thigh")
            || normal(&m.names[bones[0]]).contains("hind");
        let default_pole = if is_leg {
            body.frame.front
        } else {
            -body.frame.front
        };
        pole_parent.map_or(default_pole, |pi| {
            rest_world[pi].decomp().q.inv().rot(default_pole)
        })
    };

    let w = weight(&spec["weight"])?;
    Ok(IkGoalSpec {
        bones,
        goal,
        tip_offset,
        pole,
        pole_parent,
        weight: w,
    })
}

pub(crate) fn turn_world_axes(
    m: &Model,
    pose: &mut [Tr],
    bone: usize,
    lateral: V,
    up: V,
    forward: V,
    deg: V,
) {
    let q = (axis(forward, deg.2) * axis(up, deg.1) * axis(lateral, deg.0)).unit();
    let w = m.world(pose);
    turn(m, pose, &w, bone, q);
}

/// Moves `bone` by the model-space vector `d`.
fn shift(m: &Model, pose: &mut [Tr], bone: usize, d: V) {
    let w = m.world(pose);
    pose[bone].t = pose[bone].t + m.parent[bone].map_or(d, |pi| w[pi].inv_dir(d));
}

/// `{fwd,right,up}` meters along `axes` = [front, right, up], in model units.
fn along(v: &J, axes: [V; 3], per_m: f64) -> R<V> {
    let mut out = V::default();
    for (k, ax) in ["fwd", "right", "up"].into_iter().zip(axes) {
        out = out + ax * (v[k].opt_f(0.)? * per_m);
    }
    Ok(out)
}

/// Turns `bones` root-most first, each by `ypr` / count about its parent's carried frame.
fn turn_carried(m: &Model, body: &Body, pose: &mut [Tr], bones: &[usize], ypr: [f64; 3]) {
    let share = 1. / bones.len() as f64;
    for &b in bones {
        let w = m.world(pose);
        let f = &body.frame;
        let axes = m.parent[b].map_or([f.front, f.right, f.up], |p| body.carried(m, &w, p));
        turn(m, pose, &w, b, turn_q(axes, ypr.map(|x| x * share)));
    }
}

pub fn synthesize(
    m: &Model,
    base_poses: Option<&[Vec<Tr>]>,
    j: &J,
    fps: f64,
) -> R<(Vec<Vec<Tr>>, usize, Vec<J>)> {
    let _ = fps;
    let items = j["keyposes"].list()?;
    if items.is_empty() {
        return fail("keyposes cannot be empty");
    }
    if m.rest.is_empty() {
        return fail("keypose synthesis requires at least one node");
    }

    let body = Body::resolve(m, &j["rig_roles"], "rig_roles")?;
    let rest_world = m.world(&m.rest);
    // model units per meter, read only when a key moves in meters
    let per_m = || -> R<f64> {
        let mpu = crate::input_doc(j, "config")?["meters_per_unit"].opt_f(1.)?;
        if mpu <= 0. {
            return fail(&format!(
                "config.meters_per_unit {mpu}: move_m needs a positive value"
            ));
        }
        Ok(1. / mpu)
    };

    struct KeyPoseData {
        frame: usize,
        pose: Vec<Tr>,
        curve: J,
        iks: Vec<(IkGoalSpec, ReachMiss)>,
    }

    let mut parsed_keys: Vec<(&J, usize)> = Vec::with_capacity(items.len());
    let mut prev_f = None;
    for entry in items {
        let f = entry["frame"].u()?;
        if prev_f.is_some_and(|p| p >= f) {
            return fail("keyposes frames must strictly increase");
        }
        prev_f = Some(f);
        parsed_keys.push((entry, f));
    }

    let max_kf = parsed_keys.last().map_or(0, |k| k.1);
    let default_n = base_poses.map_or(max_kf + 1, |p| p.len()).max(max_kf + 1);
    let n = j["frames"].opt_u(default_n)?;
    if n < 2 || n <= max_kf {
        return fail(&format!(
            "keyposes frames {n}: need at least 2 frames and more than the last key frame {max_kf}"
        ));
    }
    crate::clip_edit::pose_budget(n as f64 - 1., m, j)?;

    let root_id = body.legacy_root(m);
    let (lateral, forward) = body.legacy_axes();
    let torso_bones: Vec<usize> = body.spine.iter().copied().chain(body.chest).collect();
    let mut built_keys = Vec::with_capacity(parsed_keys.len());

    for (k, (entry, f)) in parsed_keys.into_iter().enumerate() {
        let mut pose = if let Some(base) = base_poses {
            base[f.min(base.len() - 1)].clone()
        } else {
            m.rest.clone()
        };
        // the key's heading frame: its base pose, before the key's own edits
        let heading = body.heading(m, &m.world(&pose));

        if entry["root_offset"] != J::Null {
            shift(m, &mut pose, root_id, vec3(&entry["root_offset"])?);
        }
        if entry["root_rot_deg"] != J::Null {
            let q = Q::from_euler_zyx_deg(vec3(&entry["root_rot_deg"])?);
            pose[root_id].q = (pose[root_id].q * q).unit();
        }
        if entry["torso_tilt_deg"] != J::Null {
            let r = vec3(&entry["torso_tilt_deg"])?;
            if !torso_bones.is_empty() {
                let share = 1.0 / torso_bones.len() as f64;
                for &b in &torso_bones {
                    turn_world_axes(m, &mut pose, b, lateral, V::Y, forward, r * share);
                }
            } else {
                turn_world_axes(m, &mut pose, root_id, lateral, V::Y, forward, r);
            }
        }
        if entry["bone_rot_deg"] != J::Null {
            for (bname, bval) in entry["bone_rot_deg"].obj()? {
                let path = format!("keyposes[{k}].bone_rot_deg.{bname}");
                let bi = body.bone(m, bname, &path)?;
                let q = Q::from_euler_zyx_deg(vec3(bval)?);
                pose[bi].q = (pose[bi].q * q).unit();
            }
        }
        if entry["move_m"] != J::Null {
            shift(
                m,
                &mut pose,
                root_id,
                along(&entry["move_m"], heading, per_m()?)?,
            );
        }
        if entry["turn_deg"] != J::Null {
            let ypr = |v: &J| -> R<[f64; 3]> {
                Ok([
                    v["yaw"].opt_f(0.)?,
                    v["pitch"].opt_f(0.)?,
                    v["roll"].opt_f(0.)?,
                ])
            };
            let turns = entry["turn_deg"].obj()?;
            if let Some(v) = turns.get("root") {
                // pivot at the pelvis: turn the root, then put the pelvis back where it was
                let pivot = body.pelvis.unwrap_or(root_id);
                let w = m.world(&pose);
                let before = w[pivot].1;
                turn(m, &mut pose, &w, root_id, turn_q(heading, ypr(v)?));
                let after = m.world(&pose)[pivot].1;
                shift(m, &mut pose, root_id, before - after);
            }
            // torso, neck, then single bones in hierarchy order (the object's keys come sorted)
            let mut parts = vec![];
            for (key, v) in turns {
                let path = format!("keyposes[{k}].turn_deg.{key}");
                let (rank, bones) = match key.as_str() {
                    "root" => continue,
                    "torso" if torso_bones.is_empty() => (0, vec![body.bone(m, "chest", &path)?]),
                    "torso" => (0, torso_bones.clone()),
                    "neck" => {
                        let list: Vec<usize> = body.neck.iter().copied().chain(body.head).collect();
                        if list.is_empty() {
                            (1, vec![body.bone(m, "head", &path)?])
                        } else {
                            (1, list)
                        }
                    }
                    name => {
                        let b = body.bone(m, name, &path)?;
                        let at = m.order.iter().position(|&i| i == b);
                        (2 + at.unwrap_or(m.order.len()), vec![b])
                    }
                };
                parts.push((rank, bones, ypr(v)?));
            }
            parts.sort_by_key(|p| p.0);
            for (_, bones, angles) in parts {
                turn_carried(m, &body, &mut pose, &bones, angles);
            }
        }

        let mut iks = Vec::new();
        for (i, ik_j) in entry["ik"].list()?.iter().enumerate() {
            let path = format!("keyposes[{k}].ik[{i}]");
            let moved = if ik_j["move_m"] != J::Null {
                Some(along(&ik_j["move_m"], heading, per_m()?)?)
            } else {
                None
            };
            let goal_spec = parse_ik_spec(m, &body, &rest_world, &pose, moved, ik_j, &path)?;
            let mut miss = ReachMiss::default();
            miss.add(f, solve_ik_goal(m, &mut pose, &goal_spec));
            iks.push((goal_spec, miss));
        }

        let _ = eval_action_curve(&entry["curve"], 0.5)?;
        built_keys.push(KeyPoseData {
            frame: f,
            pose,
            curve: entry["curve"].clone(),
            iks,
        });
    }

    let mut poses = vec![Vec::new(); n];
    for slot in poses.iter_mut().take(built_keys[0].frame + 1) {
        *slot = built_keys[0].pose.clone();
    }
    for k in &built_keys {
        poses[k.frame] = k.pose.clone();
    }
    let last_pose = &built_keys.last().unwrap().pose;
    for slot in poses
        .iter_mut()
        .take(n)
        .skip(built_keys.last().unwrap().frame)
    {
        *slot = last_pose.clone();
    }

    for k in 1..built_keys.len() {
        let [ka, kb] = built_keys.get_disjoint_mut([k - 1, k]).unwrap();
        let span = (kb.frame - ka.frame) as f64;
        for (f, pose_slot) in poses
            .iter_mut()
            .enumerate()
            .take(kb.frame)
            .skip(ka.frame + 1)
        {
            let u = (f - ka.frame) as f64 / span;
            let s = eval_action_curve(&ka.curve, u)?;
            let mut pose: Vec<Tr> = ka
                .pose
                .iter()
                .zip(&kb.pose)
                .map(|(a, b)| Tr {
                    t: a.t + (b.t - a.t) * s,
                    q: slerp_unclamped(a.q, b.q, s),
                    s: a.s.lerp(b.s, u),
                })
                .collect();

            // Re-solve IK along interpolated goal for any chain keyed in both endpoints
            for (ia, miss) in &mut ka.iks {
                if let Some((ib, _)) = kb.iks.iter().find(|x| x.0.bones == ia.bones) {
                    let interp = IkGoalSpec {
                        bones: ia.bones,
                        goal: ia.goal + (ib.goal - ia.goal) * s,
                        tip_offset: ia.tip_offset.lerp(ib.tip_offset, u),
                        pole: ia.pole.lerp(ib.pole, u),
                        pole_parent: ib.pole_parent.or(ia.pole_parent),
                        weight: ia.weight + (ib.weight - ia.weight) * u,
                    };
                    miss.add(f, solve_ik_goal(m, &mut pose, &interp));
                }
            }
            *pose_slot = pose;
        }
    }

    let mut report = vec![];
    for (k, key) in built_keys.iter().enumerate() {
        for (g, miss) in &key.iks {
            let mut row = obj([
                ("keypose", num(k)),
                ("frame", num(key.frame)),
                ("bones", arr(g.bones.map(|b| st(&m.names[b])))),
            ]);
            miss.fill(&mut row);
            report.push(row);
        }
    }
    Ok((poses, n, report))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_curves_hit_endpoints_and_shape() {
        for name in [
            "linear",
            "step",
            "ease",
            "ease_in",
            "ease_out",
            "anticipation",
            "overshoot",
            "settle",
        ] {
            let j = st(name);
            assert!(eval_action_curve(&j, 0.0).unwrap().abs() < 1e-12, "{name}");
            assert!(
                (eval_action_curve(&j, 1.0).unwrap() - 1.0).abs() < 1e-12,
                "{name}"
            );
        }
        assert!(eval_action_curve(&st("anticipation"), 0.16).unwrap() < 0.0);
        assert!(eval_action_curve(&st("overshoot"), 0.75).unwrap() > 1.0);
        let sq = slerp_unclamped(Q::default(), axis(V::Y, 90.0), 1.5);
        let q_expected = axis(V::Y, 135.0);
        assert!(sq.dot(q_expected).abs() > 0.9999);
    }
}
