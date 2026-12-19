//! `clip-edit` reach engine: analytical two-bone arm IK (law of cosines in `kinematics::ik`),
//! soft reach + clavicle assist, wrist/grip-offset alignment, per-frame prop locking
//! (`hand_to_prop` / `prop_to_hand`) and declarative finger grip poses. Legacy `ik_targets`
//! run through the same per-frame solver. Solves only rotate joints, so bone lengths never change.
use crate::body::Body;
use crate::kinematics::{ReachMiss, axis, ik, range, reach_deficit, turn, vec3, weight};
use crate::motion_diff::round4;
use crate::timeline::smoothstep;
use crate::{R, fail, json::*, math::*, model::*};

pub(crate) const FINGER_WORDS: [&str; 7] = [
    "index", "middle", "ring", "pinky", "little", "thumb", "finger",
];
/// Clavicle assist engages smoothly from this fraction of the arm's reach.
const ASSIST_FROM: f64 = 0.9;
/// `reach_ik` fields only one mode reads; an entry of the other mode ignores them.
const MODE_ONLY_FIELDS: &[(&str, &str)] = &[
    ("target_pos", "hand_to_prop"),
    ("target_rotation", "hand_to_prop"),
    ("palm_clearance_cm", "hand_to_prop"),
    ("surface_normal", "hand_to_prop"),
    ("pole_target", "hand_to_prop"),
    ("soft_reach", "hand_to_prop"),
    ("clavicle_assist", "hand_to_prop"),
    ("max_clavicle_deg", "hand_to_prop"),
    ("elbow_swivel_deg", "hand_to_prop"),
    ("reach_start", "hand_to_prop"),
    ("contact_start", "hand_to_prop"),
    ("contact_end", "hand_to_prop"),
    ("release_end", "hand_to_prop"),
    ("blend_in_frames", "hand_to_prop"),
    ("hold_frames", "hand_to_prop"),
    ("blend_out_frames", "hand_to_prop"),
    ("grab_frame", "prop_to_hand"),
    ("release_frame", "prop_to_hand"),
    ("attach_blend_frames", "prop_to_hand"),
    ("after_release", "prop_to_hand"),
    ("grip_tolerance_deg", "prop_to_hand"),
];

/// Lists in `adjusted` every `reach_ik` field the entry's mode does not read.
pub(crate) fn report_ignored(spec: &J) -> R<()> {
    for (i, g) in spec.list()?.iter().enumerate() {
        let mode = g["mode"].s().unwrap_or("hand_to_prop");
        if !matches!(mode, "hand_to_prop" | "prop_to_hand") {
            continue;
        }
        for (field, _) in MODE_ONLY_FIELDS
            .iter()
            .filter(|(f, m)| g[*f] != J::Null && *m != mode)
        {
            crate::system::adjusted(
                &format!("reach_ik.{i}.{field}"),
                g[*field].clone(),
                J::Null,
                "ignored_by_mode",
            );
        }
        if mode == "prop_to_hand" && g["prop_socket"] != J::Null && g["prop_anchor"] != J::Null {
            crate::system::adjusted(
                &format!("reach_ik.{i}.prop_anchor"),
                g["prop_anchor"].clone(),
                J::Null,
                "socket_is_anchor",
            );
        }
    }
    Ok(())
}

/// Whether one `reach_ik` entry parses on a clip of `n` frames (candidate validation only).
pub(crate) fn check_entry(m: &Model, g: &J, n: usize, unit_cm: f64) -> R<()> {
    let body = Body::resolve(m, &J::Null, "rig_roles")?;
    parse_reach(m, &body, &m.world(&m.rest), g, n, unit_cm).map(|_| ())
}

/// Built-in finger curl of each hand preset in degrees, [thumb, index, other fingers], and whether
/// `curl_strength` multiplies it (shared by `hand_poses` and `reach_ik.grip_pose`).
const HAND_PRESETS: [(&str, [f64; 3], bool); 9] = [
    ("open", [0., 0., 0.], false),
    ("point", [30., 0., 70.], false),
    ("grip", [30., 45., 45.], false),
    ("fist", [30., 70., 70.], false),
    ("relax", [10., 15., 15.], false),
    ("cylinder_grip", [40., 80., 80.], true),
    ("box_support", [5., 3., 3.], false),
    ("flat_palm", [5., 3., 3.], false),
    ("pinch", [35., 45., 20.], false),
];

fn hand_preset(preset: &str) -> R<([f64; 3], bool)> {
    match HAND_PRESETS.iter().find(|p| p.0 == preset) {
        Some(&(_, deg, scaled)) => Ok((deg, scaled)),
        None => fail(&format!("unknown hand preset '{preset}'")),
    }
}

/// Local finger curl for a hand preset: the thumb turns about its local +Y, the other fingers
/// about their local +X.
pub(crate) fn finger_curl(preset: &str, bone_lower: &str, curl: f64) -> R<Q> {
    let (deg, scaled) = hand_preset(preset)?;
    let thumb = bone_lower.contains("thumb");
    let deg = deg[if thumb {
        0
    } else if bone_lower.contains("index") {
        1
    } else {
        2
    }];
    let deg = if scaled { curl * deg } else { deg };
    Ok(axis(if thumb { V::Y } else { V(1., 0., 0.) }, deg))
}

/// `tool preset hand_pose|grip_pose <name>`: the finger curl `finger_curl` applies for a preset.
pub(crate) fn finger_pose_table(preset: &str) -> R<J> {
    let (deg, scaled) = hand_preset(preset)?;
    let mut out = obj([
        ("cols", arr(["thumb", "index", "other"].map(st))),
        ("deg", nums(deg)),
        (
            "axis_local",
            arr([nums([0., 1., 0.]), nums([1., 0., 0.]), nums([1., 0., 0.])]),
        ),
        (
            "bones",
            st(
                "lowercase name contains index middle ring pinky little thumb or finger (hand_poses: on the side; grip_pose: under the hand); column thumb if it contains thumb, else index if it contains index, else other; pose = rest rotation x turn(axis_local, deg)",
            ),
        ),
    ]);
    if scaled {
        out["deg_scale"] = st("curl_strength (0..1, default 0.8)");
    }
    Ok(out)
}

/// Smoothstep (cubic Hermite) envelope: 0→1 over `rs..cs`, hold to `ce`, 1→0 over `ce..re`.
#[derive(Clone, Copy)]
struct Window {
    rs: usize,
    cs: usize,
    ce: usize,
    re: usize,
}
impl Window {
    fn weight(self, f: usize) -> f64 {
        if f < self.rs || f > self.re {
            return 0.;
        }
        let ramp = |d: usize, k: usize| {
            if d >= k {
                1.
            } else {
                smoothstep(d as f64 / k as f64)
            }
        };
        ramp(f - self.rs, self.cs.saturating_sub(self.rs))
            .min(ramp(self.re - f, self.re.saturating_sub(self.ce)))
    }
}

struct Chain {
    clavicle: Option<usize>,
    upper: usize,
    fore: usize,
    hand: usize,
}

/// Where the grip point (hand-local `offset`) must land; `Anchor` covers props, sockets and bones.
enum Goal {
    Point(V),
    Anchor { node: usize, local: V },
}
enum Rot {
    /// Keep the animated hand world rotation.
    Keep,
    World(Q),
    /// Relative to the goal node's world rotation.
    Rel(Q),
}
enum Pole {
    Auto {
        left: bool,
    },
    Dir(V),
    Target(V),
    /// Keep the current elbow bend plane (legacy `ik_targets` without `pole`).
    CurrentBend,
}
enum Action {
    Reach {
        goal: Goal,
        rot: Rot,
        pole: Pole,
        soft: f64,
        clavicle_deg: f64,
        swivel_deg: f64,
    },
    Carry {
        prop: usize,
        anchor: V,
        rel: Option<Q>,
        grab: usize,
        release: usize,
        hold: bool,
    },
}
struct Entry {
    chain: Chain,
    offset: V,
    weight: f64,
    window: Window,
    fingers: Vec<(usize, Q)>,
    fingers_overridden: usize,
    preset_empty: bool,
    action: Action,
}
#[derive(Default)]
struct Stats {
    checked: usize,
    /// Solver error (grip point to goal) on the solved pose, before the ik_weight blend.
    max_err: f64,
    sum_err: f64,
    /// Same distance on the pose this entry leaves (after the blend).
    final_max: f64,
    final_sum: f64,
    miss: ReachMiss,
    max_clav_deg: f64,
}
impl Stats {
    fn add(&mut self, err: f64, fin: f64) {
        self.checked += 1;
        self.max_err = self.max_err.max(err);
        self.sum_err += err;
        self.final_max = self.final_max.max(fin);
        self.final_sum += fin;
    }
    fn mean(&self, sum: f64) -> f64 {
        if self.checked > 0 {
            sum / self.checked as f64
        } else {
            0.
        }
    }
}

fn descends(m: &Model, node: usize, anc: usize) -> bool {
    std::iter::successors(m.parent[node], |&p| m.parent[p]).any(|p| p == anc)
}

fn quat(j: &J) -> R<Option<Q>> {
    Ok(if *j == J::Null {
        None
    } else {
        Some(Q::from(j.numbers::<4>()?))
    })
}

fn chain(m: &Model, body: &Body, g: &J) -> R<Chain> {
    let c = if g["bones"] != J::Null {
        let ids = g["bones"]
            .items()?
            .iter()
            .map(|b| m.id(b.s()?))
            .collect::<R<Vec<_>>>()?;
        match ids[..] {
            [upper, fore, hand] => Chain {
                clavicle: None,
                upper,
                fore,
                hand,
            },
            [c, upper, fore, hand] => Chain {
                clavicle: Some(c),
                upper,
                fore,
                hand,
            },
            _ => return fail("reach_ik.bones needs [clavicle?, upper, fore, hand]"),
        }
    } else {
        let arm = match g["arm"].s()? {
            "right_arm" => &body.arms[1],
            "left_arm" => &body.arms[0],
            _ => return fail("reach_ik.arm must be left_arm or right_arm"),
        };
        let Some((c, [upper, fore, hand])) =
            arm.as_ref().and_then(|l| Some((l.girdle, l.chain()?)))
        else {
            return fail("reach_ik: could not detect the arm chain; pass bones");
        };
        Chain {
            clavicle: c.filter(|&c| c != upper),
            upper,
            fore,
            hand,
        }
    };
    if !descends(m, c.fore, c.upper)
        || !descends(m, c.hand, c.fore)
        || c.clavicle.is_some_and(|cl| !descends(m, c.upper, cl))
    {
        return fail("reach_ik chain bones must be an ancestor chain clavicle→upper→fore→hand");
    }
    Ok(c)
}

fn finger_targets(m: &Model, hand: usize, gp: &J) -> R<Vec<(usize, Q)>> {
    if *gp == J::Null {
        return Ok(vec![]);
    }
    let preset = gp["preset"].s()?;
    let curl = gp["curl_strength"].opt_f(0.8)?;
    if !(0.0..=1.).contains(&curl) {
        return fail("grip_pose.curl_strength must be within 0..1");
    }
    let mut out = vec![];
    for &i in &m.order {
        let s = m.names[i].to_lowercase();
        if descends(m, i, hand) && FINGER_WORDS.iter().any(|k| s.contains(k)) {
            out.push((i, m.rest[i].q * finger_curl(preset, &s, curl)?));
        }
    }
    Ok(out)
}

/// Outward normal (node-local) of the node's rigid mesh triangle nearest to `p`.
fn mesh_normal(m: &Model, node: usize, p: V) -> R<V> {
    let mut best: Option<(f64, V)> = None;
    for mesh in m
        .meshes
        .iter()
        .filter(|x| x.node == node && x.binds.is_empty())
    {
        for t in &mesh.triangles {
            let tri = t.map(|i| mesh.verts[i]);
            let n = (tri[1] - tri[0]).cross(tri[2] - tri[0]);
            let d = crate::surface::closest_offset(p, tri).len();
            if n.len() > 1e-15 && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, n.unit()));
            }
        }
    }
    best.map(|b| b.1).ok_or_else(|| {
        "palm_clearance_cm needs a rigid mesh on the prop node or surface_normal".into()
    })
}

/// Parses one `reach_ik` entry; returns it with the matching Stage 2 `grip_checks` item (if expressible).
fn parse_reach(
    m: &Model,
    body: &Body,
    rest: &World,
    g: &J,
    n: usize,
    unit_cm: f64,
) -> R<(Entry, Option<J>)> {
    let chain = chain(m, body, g)?;
    let offset = vec3(&g["hand_offset"])?;
    let mut fingers = finger_targets(m, chain.hand, &g["grip_pose"])?;
    let preset_empty = fingers.is_empty();
    let mut overridden = std::collections::BTreeSet::new();
    for item in g["finger_overrides"].list()? {
        let id = m.id(item["bone"].s()?)?;
        if !descends(m, id, chain.hand) || !overridden.insert(id) {
            return fail("finger_overrides bones must be unique descendants of the hand");
        }
        let q = quat(&item["rotation"])?.ok_or("finger override needs rotation")?;
        if let Some(target) = fingers.iter_mut().find(|(node, _)| *node == id) {
            target.1 = q;
        } else {
            fingers.push((id, q));
        }
    }
    let node = |k: &str| g[k].s().ok().map(|s| m.id(s)).transpose();
    let (prop, socket) = (node("prop")?, node("prop_socket")?);
    let hand_name = st(&m.bone_ref(chain.hand));
    let tol_cm = g["grip_tolerance_cm"].opt_f(0.05)?;
    let (window, action, check) = match g["mode"].s().unwrap_or("hand_to_prop") {
        "hand_to_prop" => {
            let clear = g["palm_clearance_cm"].opt_f(0.)?;
            if clear < 0. {
                return fail(&format!("palm_clearance_cm {clear} must be >= 0"));
            }
            let push = clear / unit_cm;
            let given_normal = (g["surface_normal"] != J::Null)
                .then(|| vec3(&g["surface_normal"]).map(V::unit))
                .transpose()?;
            let goal = match (g["target_pos"] != J::Null, prop.or(socket)) {
                (true, None) => {
                    let p = V::from(g["target_pos"].numbers::<3>()?);
                    match given_normal {
                        _ if push == 0. => Goal::Point(p),
                        Some(nrm) => Goal::Point(p + nrm * push),
                        None => {
                            return fail("palm_clearance_cm with target_pos needs surface_normal");
                        }
                    }
                }
                (false, Some(node)) if prop.is_none() || socket.is_none() => {
                    let anchor = vec3(&g["prop_anchor"])?;
                    let local = if push > 0. {
                        let nrm = match given_normal {
                            Some(v) => v,
                            None => mesh_normal(m, node, anchor)?,
                        };
                        anchor + nrm * (push / rest[node].dir(nrm).len().max(1e-12))
                    } else {
                        anchor
                    };
                    Goal::Anchor { node, local }
                }
                _ => return fail("reach_ik needs exactly one of target_pos, prop or prop_socket"),
            };
            let rot = match (quat(&g["target_rotation"])?, quat(&g["rel_rotation"])?) {
                (Some(q), None) => Rot::World(q),
                (None, Some(q)) if matches!(goal, Goal::Anchor { .. }) => Rot::Rel(q),
                (None, None) => Rot::Keep,
                _ => {
                    return fail(
                        "use target_rotation, or rel_rotation with a prop/prop_socket goal",
                    );
                }
            };
            let pole = if g["pole_target"] != J::Null {
                Pole::Target(vec3(&g["pole_target"])?)
            } else {
                Pole::Auto {
                    left: side(&m.names[chain.hand]) == Some(true),
                }
            };
            let soft = g["soft_reach"].opt_f(0.98)?;
            if soft < 0. {
                return fail(&format!("soft_reach {soft} must be >= 0"));
            }
            let clavicle_deg = if g["clavicle_assist"] == J::Bool(true) {
                g["max_clavicle_deg"].opt_f(12.)?
            } else {
                0.
            };
            if clavicle_deg < 0. {
                return fail(&format!("max_clavicle_deg {clavicle_deg} must be >= 0"));
            }
            let duration = ["blend_in_frames", "hold_frames", "blend_out_frames"]
                .iter()
                .any(|k| g[k] != J::Null);
            let window = if duration {
                if ["contact_start", "contact_end", "release_end"]
                    .iter()
                    .any(|k| g[k] != J::Null)
                {
                    return fail("use either absolute frames or blend_in/hold/blend_out durations");
                }
                let rs = g["reach_start"].opt_u(0)?;
                let bi = g["blend_in_frames"].opt_u(0)?;
                let bo = g["blend_out_frames"].opt_u(0)?;
                let cs = rs.checked_add(bi).ok_or("reach timing overflow")?;
                let default_hold = n
                    .saturating_sub(1)
                    .checked_sub(bo)
                    .and_then(|end| end.checked_sub(cs))
                    .ok_or("reach durations exceed frames")?;
                let ce = cs
                    .checked_add(g["hold_frames"].opt_u(default_hold)?)
                    .ok_or("reach timing overflow")?;
                let re = ce.checked_add(bo).ok_or("reach timing overflow")?;
                Window { rs, cs, ce, re }
            } else {
                let cs = g["contact_start"].opt_u(0)?;
                let ce = g["contact_end"].opt_u(n - 1)?;
                Window {
                    rs: g["reach_start"].opt_u(cs)?,
                    cs,
                    ce,
                    re: g["release_end"].opt_u(ce)?,
                }
            };
            let (cs, ce) = (window.cs, window.ce);
            let check = match goal {
                // The grip point sits `clear` off the surface by design, so judge gap/penetration instead.
                Goal::Anchor { node, .. } if clear > 0. && prop.is_some() => Some(obj([
                    ("mode", st("surface_contact")),
                    ("hand_bone", hand_name),
                    ("prop", st(&m.bone_ref(node))),
                    ("active_frames", arr([num(cs), num(ce)])),
                    ("max_gap_cm", J::Num(clear + 1.)),
                    ("max_penetration_cm", J::Num(tol_cm)),
                ])),
                Goal::Anchor { node, .. } if socket.is_some() && push == 0. => Some(obj([
                    ("hand_bone", hand_name),
                    ("prop_socket", st(&m.bone_ref(node))),
                    ("hand_offset", nums(offset.a())),
                    ("active_frames", arr([num(cs), num(ce)])),
                    ("max_distance_cm", J::Num(tol_cm)),
                ])),
                Goal::Anchor { node, local } => Some(obj([
                    ("hand_bone", hand_name),
                    ("prop", st(&m.bone_ref(node))),
                    ("prop_anchor", nums(local.a())),
                    ("hand_offset", nums(offset.a())),
                    ("active_frames", arr([num(cs), num(ce)])),
                    ("max_distance_cm", J::Num(tol_cm)),
                ])),
                Goal::Point(_) => None,
            };
            let swivel_deg = g["elbow_swivel_deg"].opt_f(0.)?;
            if !(-180.0..=180.).contains(&swivel_deg) {
                return fail("elbow_swivel_deg must be within -180..180");
            }
            let action = Action::Reach {
                goal,
                rot,
                pole,
                soft,
                clavicle_deg,
                swivel_deg,
            };
            (window, action, check)
        }
        "prop_to_hand" => {
            let (prop, anchor) = match (prop, socket) {
                (Some(p), None) => (p, vec3(&g["prop_anchor"])?),
                (None, Some(s)) => {
                    let p = m.parent[s].ok_or("prop_socket needs a parent prop node")?;
                    (p, rest[p].inv_dir(rest[s].1 - rest[p].1))
                }
                _ => return fail("prop_to_hand needs exactly one of prop or prop_socket"),
            };
            let grab = g["grab_frame"].u()?;
            let release = g["release_frame"].opt_u(n - 1)?;
            let blend = g["attach_blend_frames"].opt_u(2)?;
            if grab > release || release >= n {
                return fail(&format!(
                    "prop_to_hand needs grab_frame <= release_frame < frames ({n}); got grab_frame {grab}, release_frame {release}"
                ));
            }
            let hold = match g["after_release"].s().unwrap_or("hold") {
                "hold" => true,
                "return" => false,
                _ => return fail("after_release must be hold or return"),
            };
            let window = Window {
                rs: grab.saturating_sub(blend),
                cs: grab,
                ce: release,
                re: release.saturating_add(blend).min(n - 1),
            };
            let check = obj([
                ("hand_bone", hand_name),
                ("prop", st(&m.bone_ref(prop))),
                ("prop_anchor", nums(anchor.a())),
                ("hand_offset", nums(offset.a())),
                ("active_frames", arr([num(grab), num(release)])),
                ("max_distance_cm", J::Num(tol_cm)),
                ("lock_initial_grip_rotation", J::Bool(true)),
                ("max_angle_deg", J::Num(g["grip_tolerance_deg"].opt_f(0.5)?)),
            ]);
            let rel = quat(&g["rel_rotation"])?;
            let action = Action::Carry {
                prop,
                anchor,
                rel,
                grab,
                release,
                hold,
            };
            (window, action, Some(check))
        }
        _ => return fail("reach_ik.mode must be hand_to_prop or prop_to_hand"),
    };
    if !(window.rs <= window.cs
        && window.cs <= window.ce
        && window.ce <= window.re
        && window.re < n)
    {
        return fail(
            "reach_ik frames need reach_start <= contact_start <= contact_end <= release_end < frames",
        );
    }
    let entry = Entry {
        chain,
        offset,
        weight: weight(&g["ik_weight"])?,
        window,
        fingers,
        fingers_overridden: overridden.len(),
        preset_empty,
        action,
    };
    Ok((entry, check))
}

/// Default elbow pole from the torso frame: down, outward and slightly back.
fn auto_pole(body: &Body, w: &World, left: bool) -> Option<V> {
    let top = body.neck.first().copied().or(body.head).or(body.chest)?;
    let up = (w[top].1 - w[body.pelvis?].1).unit();
    let upper = |i: usize| body.arms[i].as_ref().and_then(|l| l.upper);
    let lat = w[upper(0)?].1 - w[upper(1)?].1;
    let lat = (lat - up * lat.dot(up)).unit();
    // labels mirrored against the measured front: L x up points backwards
    let forward = if body.frame.mirrored {
        up.cross(lat)
    } else {
        lat.cross(up)
    };
    let out = if left { lat } else { -lat };
    Some(out * 0.5 - up * 0.6 - forward * 0.4)
}

/// Solves one frame in place (rotations only). Returns (unreachable deficit, clavicle degrees).
#[allow(clippy::too_many_arguments)]
fn solve(
    m: &Model,
    body: &Body,
    p: &mut [Tr],
    c: &Chain,
    off: V,
    goal: V,
    rot: Option<Q>,
    pole: &Pole,
    soft: f64,
    clavicle_deg: f64,
    swivel_deg: f64,
) -> (f64, f64) {
    let w = m.world(p);
    let final_q = rot.unwrap_or_else(|| w[c.hand].decomp().q);
    let mut clav = 0.;
    if let Some(cl) = c.clavicle
        && clavicle_deg > 0.
    {
        let (x, y, z) = (w[c.upper].1, w[c.fore].1, w[c.hand].1);
        let wrist = goal - w[c.hand].dir(off);
        let reach = (y - x).len() + (z - y).len();
        let t = smoothstep(((wrist - x).len() / reach - ASSIST_FROM) / (1. - ASSIST_FROM));
        let full = Q::arc(x - w[cl].1, wrist - w[cl].1);
        let ang = 2. * full.1.abs().min(1.).acos();
        let lim = (clavicle_deg.to_radians() * t).min(ang);
        if lim > 1e-9 {
            turn(m, p, &w, cl, Q::default().slerp(full, lim / ang));
            clav = lim.to_degrees();
        }
    }
    let w = m.world(p);
    turn(m, p, &w, c.hand, final_q * w[c.hand].decomp().q.inv());
    let w = m.world(p);
    let x = w[c.upper].1;
    let reach = (w[c.fore].1 - x).len() + (w[c.hand].1 - w[c.fore].1).len();
    let v = goal - w[c.hand].dir(off) - x;
    let dist = v.len();
    let ds = soft * reach;
    let eff = if dist > ds && reach > ds {
        ds + (reach - ds) * (1. - (-(dist - ds) / (reach - ds)).exp())
    } else {
        dist
    };
    let ik_goal = x + v * (eff / dist.max(1e-12));
    let pole_v = match *pole {
        Pole::Auto { left } => auto_pole(body, &w, left),
        Pole::Dir(d) => Some(d),
        Pole::Target(t) => Some(t - x),
        Pole::CurrentBend => None,
    };
    // Swivel turns the bend plane about shoulder→wrist goal, so the grip point is unaffected.
    let pole_v = pole_v.map(|p| {
        if swivel_deg == 0. {
            p
        } else {
            axis((ik_goal - x).unit(), swivel_deg).rot(p)
        }
    });
    let chain = [c.upper, c.fore, c.hand];
    let pole_dir = pole_v.unwrap_or(V(0., 0., 1.));
    ik(m, p, chain, ik_goal, pole_dir, pole_v.is_some());
    if eff == dist && dist < reach {
        // Residual pass absorbs non-uniform-scale drift of the grip offset.
        let r = goal - m.world(p)[c.hand].pt(off);
        if r.len() > 1e-12 {
            ik(m, p, chain, ik_goal + r, pole_dir, pole_v.is_some());
        }
    }
    let deficit = reach_deficit(x, w[c.fore].1, w[c.hand].1, x + v);
    (deficit, clav)
}

fn to_local(m: &Model, w: &World, node: usize, t: Tr) -> Tr {
    let Some(parent) = m.parent[node] else {
        return t;
    };
    let pw = w[parent];
    let pd = pw.decomp();
    Tr {
        t: pw.inv_dir(t.t - pw.1),
        q: (pd.q.inv() * t.q).unit(),
        s: V(t.s.0 / pd.s.0, t.s.1 / pd.s.1, t.s.2 / pd.s.2),
    }
}

fn apply_entry(m: &Model, body: &Body, poses: &mut [Vec<Tr>], e: &Entry) -> Stats {
    let mut st = Stats::default();
    let c = &e.chain;
    let bones: Vec<usize> = c
        .clavicle
        .into_iter()
        .chain([c.upper, c.fore, c.hand])
        .collect();
    let carry_rel = match e.action {
        Action::Carry {
            prop,
            rel: None,
            grab,
            ..
        } => {
            let w = m.world(&poses[grab]);
            Some(w[c.hand].decomp().q.inv() * w[prop].decomp().q)
        }
        Action::Carry { rel, .. } => rel,
        Action::Reach { .. } => None,
    };
    let mut held: Option<Tr> = None;
    for (f, pose) in poses.iter_mut().enumerate() {
        let wt = e.weight * e.window.weight(f);
        match &e.action {
            Action::Reach {
                goal,
                rot,
                pole,
                soft,
                clavicle_deg,
                swivel_deg,
            } if e.window.weight(f) > 0. => {
                let w = m.world(pose);
                let (target, frame_q) = match *goal {
                    Goal::Point(p) => (p, Q::default()),
                    Goal::Anchor { node, local } => (w[node].pt(local), w[node].decomp().q),
                };
                let want = match *rot {
                    Rot::Keep => None,
                    Rot::World(q) => Some(q),
                    Rot::Rel(q) => Some(frame_q * q),
                };
                let mut solved = pose.clone();
                let (deficit, clav) = solve(
                    m,
                    body,
                    &mut solved,
                    c,
                    e.offset,
                    target,
                    want,
                    pole,
                    *soft,
                    *clavicle_deg,
                    *swivel_deg,
                );
                for &i in &bones {
                    pose[i].q = if wt >= 1. - 1e-9 {
                        solved[i].q
                    } else {
                        pose[i].q.slerp(solved[i].q, wt).unit()
                    };
                }
                st.miss.add(f, deficit);
                st.max_clav_deg = st.max_clav_deg.max(clav);
                if e.window.weight(f) >= 0.999 {
                    let err = (m.world(&solved)[c.hand].pt(e.offset) - target).len();
                    // At full weight the chain bones are the solved ones, so the final error is `err`.
                    let fin = if wt >= 1. - 1e-9 {
                        err
                    } else {
                        let w = m.world(pose);
                        let goal = match *goal {
                            Goal::Point(p) => p,
                            Goal::Anchor { node, local } => w[node].pt(local),
                        };
                        (w[c.hand].pt(e.offset) - goal).len()
                    };
                    st.add(err, fin);
                }
            }
            Action::Carry {
                prop,
                anchor,
                grab,
                release,
                hold,
                ..
            } => {
                let w = m.world(pose);
                let orig = w[*prop].decomp();
                let (target, a) = if f > *release {
                    let a = if *hold { 1. } else { e.window.weight(f) };
                    (held, a)
                } else {
                    let h = w[c.hand];
                    let q = (h.decomp().q * carry_rel.unwrap()).unit();
                    let basis = Tr {
                        t: V::default(),
                        q,
                        s: orig.s,
                    }
                    .mat();
                    let attached = Tr {
                        t: h.pt(e.offset) - basis.dir(*anchor),
                        q,
                        s: orig.s,
                    };
                    if f == *release {
                        held = Some(attached);
                    }
                    (
                        Some(attached),
                        if f >= *grab { 1. } else { e.window.weight(f) },
                    )
                };
                if let Some(t) = target.filter(|_| a > 0.) {
                    let t = if a >= 1. - 1e-9 {
                        t
                    } else {
                        Tr {
                            t: orig.t.lerp(t.t, a),
                            q: orig.q.slerp(t.q, a),
                            s: orig.s,
                        }
                    };
                    pose[*prop] = to_local(m, &w, *prop, t);
                }
                if (*grab..=*release).contains(&f) {
                    let w = m.world(pose);
                    let err = (w[c.hand].pt(e.offset) - w[*prop].pt(*anchor)).len();
                    st.add(err, err);
                }
            }
            Action::Reach { .. } => {}
        }
        if wt > 0. {
            for &(i, q) in &e.fingers {
                pose[i].q = if wt >= 1. - 1e-9 {
                    q
                } else {
                    pose[i].q.slerp(q, wt).unit()
                };
            }
        }
    }
    st
}

pub(crate) struct ReachOut {
    pub report: J,
    pub checks: Vec<J>,
    pub warnings: Vec<J>,
    pub baked_entries: Vec<J>,
    pub spans: std::collections::BTreeMap<usize, (usize, usize)>,
}

/// `clip-edit.reach_ik`: applies every entry in order (later entries see earlier results).
pub(crate) fn apply_reach(
    m: &Model,
    poses: &mut [Vec<Tr>],
    spec: &J,
    unit_cm: f64,
) -> R<Option<ReachOut>> {
    let items = spec.list()?;
    if items.is_empty() {
        return Ok(None);
    }
    let body = Body::resolve(m, &J::Null, "rig_roles")?;
    let rest = m.world(&m.rest);
    let n = poses.len();
    let mut out = ReachOut {
        report: arr([]),
        checks: vec![],
        warnings: vec![],
        baked_entries: vec![],
        spans: std::collections::BTreeMap::new(),
    };
    for (i, g) in items.iter().enumerate() {
        let (e, check) = parse_reach(m, &body, &rest, g, n, unit_cm)
            .map_err(|err| format!("reach_ik[{i}]: {err}"))?;
        let id = g["id"]
            .s()
            .map_or_else(|_| format!("reach_{i}"), str::to_owned);
        // A prop_to_hand attachment is exact at any ik_weight (it blends only the fingers).
        let judged = e.weight >= 1. || matches!(e.action, Action::Carry { .. });
        if !judged && check.is_some() {
            out.warnings.push(st(&format!(
                "{id}: grip check skipped because ik_weight is below 1"
            )));
        }
        if let Some(mut c) = check.filter(|_| judged) {
            c["id"] = st(&id);
            out.checks.push(c);
        }
        if e.preset_empty && g["grip_pose"] != J::Null {
            out.warnings.push(st(&format!(
                "{id}: no finger bones under the hand; grip_pose skipped"
            )));
        }
        let s = apply_entry(m, &body, poses, &e);
        let c = &e.chain;
        let mode = if matches!(e.action, Action::Carry { .. }) {
            "prop_to_hand"
        } else {
            "hand_to_prop"
        };
        out.baked_entries.push(obj([
            ("id", st(&id)),
            ("mode", st(mode)),
            ("frames", arr([num(e.window.rs), num(e.window.re)])),
            (
                "weight",
                nums((e.window.rs..=e.window.re).map(|f| e.weight * e.window.weight(f))),
            ),
        ]));
        let prop = if let Action::Carry { prop, .. } = e.action {
            Some(prop)
        } else {
            None
        };
        for node in c
            .clavicle
            .into_iter()
            .chain([c.upper, c.fore, c.hand])
            .chain(e.fingers.iter().map(|x| x.0))
            .chain(prop)
        {
            out.spans
                .entry(node)
                .and_modify(|span| {
                    span.0 = span.0.min(e.window.rs);
                    span.1 = span.1.max(e.window.re);
                })
                .or_insert((e.window.rs, e.window.re));
        }
        let mut row = obj([
            ("id", st(&id)),
            ("mode", st(mode)),
            (
                "chain",
                arr(c
                    .clavicle
                    .into_iter()
                    .chain([c.upper, c.fore, c.hand])
                    .map(|b| st(&m.names[b]))),
            ),
            (
                "frames",
                arr([e.window.rs, e.window.cs, e.window.ce, e.window.re].map(num)),
            ),
            ("hold_frames_checked", num(s.checked)),
            ("max_error_cm", J::Num(s.max_err * unit_cm)),
            ("mean_error_cm", J::Num(s.mean(s.sum_err) * unit_cm)),
            ("final_max_error_cm", J::Num(round4(s.final_max * unit_cm))),
            (
                "final_mean_error_cm",
                J::Num(round4(s.mean(s.final_sum) * unit_cm)),
            ),
            ("fingers_posed", num(e.fingers.len())),
            ("fingers_overridden", num(e.fingers_overridden)),
            ("ik_weight", J::Num(e.weight)),
        ]);
        if s.max_clav_deg > 0. {
            row["max_clavicle_deg"] = J::Num(s.max_clav_deg);
        }
        // The numbers are the report: no warning line repeats them.
        if s.miss.fill(&mut row).is_some() {
            row["unreachable_deficit_cm"] = J::Num(s.miss.max * unit_cm);
        }
        out.report.push(row)?;
    }
    Ok(Some(out))
}

/// Legacy `clip-edit.ik_targets` (explicit 3-bone chain, `target_pos`/`target_bone`, ease frames);
/// a goal the chain cannot reach is marked on its `ik_report` row.
pub(crate) fn apply_ik_targets(m: &Model, poses: &mut [Vec<Tr>], spec: &J) -> R<Option<J>> {
    let goals = spec.list()?;
    if goals.is_empty() {
        return Ok(None);
    }
    let n = poses.len();
    let body = Body::default();
    let mut report = vec![];
    for (gi, g) in goals.iter().enumerate() {
        let what = format!("ik_targets[{gi}]");
        let bones = g["bones"].items()?;
        if bones.len() != 3 {
            return fail(&format!(
                "{what}.bones needs [upper, lower, end] bone names"
            ));
        }
        let mut ids = [0; 3];
        for (k, b) in bones.iter().enumerate() {
            ids[k] = m.id(b.s()?)?;
        }
        if g["target_actor"] != J::Null {
            return fail(&format!(
                "{what}: clip-edit targets use target_pos or target_bone (target_actor is shot-only)"
            ));
        }
        let target_bone = g["target_bone"].s().ok().map(|b| m.id(b)).transpose()?;
        let offset = vec3(&g["target_offset"])?;
        let goal = match (g["target_pos"] != J::Null, target_bone) {
            (true, None) => Goal::Point(V::from(g["target_pos"].numbers::<3>()?) + offset),
            (false, Some(node)) => Goal::Anchor {
                node,
                local: offset,
            },
            _ => {
                return fail(&format!(
                    "{what} needs exactly one of target_pos or target_bone"
                ));
            }
        };
        let pole = match &g["pole"] {
            J::Null => Pole::CurrentBend,
            p => Pole::Dir(p.numbers::<3>()?.into()),
        };
        let (a, b) = range(g, n)?;
        let e = Entry {
            chain: Chain {
                clavicle: None,
                upper: ids[0],
                fore: ids[1],
                hand: ids[2],
            },
            offset: V::default(),
            weight: weight(&g["weight"])?,
            window: Window {
                rs: a,
                cs: a + g["ease_in_f"].opt_u(0)?,
                ce: b.saturating_sub(g["ease_out_f"].opt_u(0)?),
                re: b,
            },
            fingers: vec![],
            fingers_overridden: 0,
            preset_empty: true,
            action: Action::Reach {
                goal,
                rot: Rot::Keep,
                pole,
                soft: 1.,
                clavicle_deg: 0.,
                swivel_deg: 0.,
            },
        };
        let s = apply_entry(m, &body, poses, &e);
        let mut row = obj([
            ("bones", arr(ids.iter().map(|&i| st(&m.names[i])))),
            ("frames", arr([num(a), num(b)])),
            ("frames_checked", num(s.checked)),
            ("max_error_m", J::Num(s.max_err)),
            ("mean_error_m", J::Num(s.mean(s.sum_err))),
            ("final_max_error_m", J::Num(s.final_max)),
            ("final_mean_error_m", J::Num(s.mean(s.final_sum))),
        ]);
        s.miss.fill(&mut row);
        report.push(row);
    }
    Ok(Some(arr(report)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_grip_checks_keep_the_selected_hand_and_prop() {
        let m = Model {
            names: ["Dup", "Dup", "#0", "#1", "#2"].map(String::from).to_vec(),
            parent: vec![None, Some(0), Some(1), None, Some(3)],
            order: (0..5).collect(),
            rest: vec![Tr::default(); 5],
            doc: J::Null,
            bin: vec![],
            deps: vec![],
            meshes: vec![],
        };
        let rest = m.world(&m.rest);
        for (field, target) in [("prop", "#3"), ("prop_socket", "#4")] {
            let job = obj([
                ("bones", arr(["#0", "#1", "#2"].map(st))),
                (field, st(target)),
            ]);
            let (_, check) = parse_reach(&m, &Body::default(), &rest, &job, 2, 100.).unwrap();
            let check = check.unwrap();
            assert_eq!(check["hand_bone"], st("#2"));
            assert_eq!(check[field], st(target));
        }
    }

    #[test]
    fn window_is_c1_smooth_and_holds() {
        let w = Window {
            rs: 10,
            cs: 20,
            ce: 40,
            re: 48,
        };
        assert_eq!(w.weight(9), 0.);
        assert_eq!(w.weight(10), 0.);
        assert_eq!(w.weight(15), 0.5);
        assert_eq!(w.weight(20), 1.);
        assert_eq!(w.weight(40), 1.);
        assert_eq!(w.weight(48), 0.);
        assert_eq!(w.weight(49), 0.);
        // Hermite ease: first and last steps are smaller than the middle step (no velocity jump).
        let d = |f: usize| w.weight(f + 1) - w.weight(f);
        assert!(d(10) < d(14) && d(19) < d(15));
    }

    #[test]
    fn legacy_presets_unchanged() {
        let deg = |p: &str, b: &str| 2. * finger_curl(p, b, 1.).unwrap().1.acos().to_degrees();
        assert!((deg("grip", "index1") - 45.).abs() < 1e-9);
        assert!((deg("fist", "middle2") - 70.).abs() < 1e-9);
        assert!((deg("point", "index1")).abs() < 1e-9);
        assert!((deg("grip", "thumb1") - 30.).abs() < 1e-9);
        assert!((deg("cylinder_grip", "ring1") - 80.).abs() < 1e-9);
        assert!(finger_curl("bogus", "index1", 1.).is_err());
    }

    #[test]
    fn preset_table_shows_the_applied_degrees() {
        let t = finger_pose_table("cylinder_grip").unwrap();
        assert_eq!(t["deg"], nums([40., 80., 80.]));
        assert!(t["deg_scale"] != J::Null);
        let deg = |b: &str| 2. * finger_curl("pinch", b, 0.5).unwrap().1.acos().to_degrees();
        let row = finger_pose_table("pinch").unwrap()["deg"].clone();
        assert_eq!(
            row,
            nums([deg("thumb1"), deg("index2"), deg("ring1")].map(|d| d.round()))
        );
        assert!(finger_pose_table("pinch").unwrap()["deg_scale"] == J::Null);
        assert!(finger_pose_table("bogus").is_err());
    }
}
