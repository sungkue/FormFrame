use crate::{
    R,
    anim_layers::rotation_vector,
    body::Body,
    fail,
    json::*,
    math::{M, Q, Tr, V},
    model::{Clip, Model, World},
    shot_beats::Timeline,
    tick,
};

/// Actor fields that move bones in a shot but that `Timeline::new` does not evaluate.
const NOT_EVALUATED: [&str; 9] = [
    "ik_targets",
    "look_at",
    "inherit_state",
    "flight_6dof",
    "spring_chains",
    "cloth_sway",
    "wind",
    "gaze",
    "stage",
];
const SUMMARY_COLS: [&str; 13] = [
    "b",
    "min",
    "max",
    "path_m",
    "peak_mps",
    "peak_f",
    "low_y",
    "low_f",
    "contacts",
    "seam_m",
    "seam_deg",
    "seam_dv_mps",
    "seam_dw_deg_s",
];

#[derive(Clone, Copy)]
enum Channel {
    Pos,
    Fwd,
    Up,
    Ypr,
    Vel,
    Speed,
}

impl Channel {
    fn parse(v: &J) -> R<Self> {
        Ok(match v.s()? {
            "pos" => Self::Pos,
            "fwd" => Self::Fwd,
            "up" => Self::Up,
            "ypr" => Self::Ypr,
            "vel" => Self::Vel,
            "speed" => Self::Speed,
            other => {
                return fail(&format!(
                    "sample.channels: unknown channel '{other}'; accepted: pos, fwd, up, ypr, vel, speed"
                ));
            }
        })
    }
    fn cols(self) -> &'static [&'static str] {
        match self {
            Self::Pos => &["x", "y", "z"],
            Self::Fwd => &["fx", "fy", "fz"],
            Self::Up => &["ux", "uy", "uz"],
            Self::Ypr => &["yaw", "pitch", "roll"],
            Self::Vel => &["vx", "vy", "vz"],
            Self::Speed => &["speed"],
        }
    }
}

/// Where poses come from: the model's clip in model space, or a shot actor in world space.
enum Motion {
    Clip(Clip),
    Actor(Box<Timeline>),
}

impl Motion {
    fn duration(&self) -> f64 {
        match self {
            Self::Clip(c) => c.duration,
            Self::Actor(tl) => tl.duration(),
        }
    }
    /// Model-space world and the placement into the reported space.
    fn at(&self, m: &Model, t: f64) -> (World, M) {
        match self {
            Self::Clip(c) => (m.world(&c.pose(m, t)), Tr::default().mat()),
            Self::Actor(tl) => tl.at(m, t),
        }
    }
}

/// Contact rule of contact-detect, per bone.
struct Contact {
    ground: Option<f64>,
    height: f64,
    speed: f64,
}

pub(crate) fn run(m: &Model, j: &J) -> R<J> {
    let fps = crate::tracks::rate(&j["fps"], 30.)?;
    let actor = match &j["actor"] {
        J::Null => None,
        a => {
            if a["model"] != J::Null && a["model"] != j["model"] {
                return fail("sample.actor.model: must equal model or be omitted");
            }
            let mut a = a.clone();
            if j["clip"] != J::Null {
                if a["clip"] != J::Null && a["clip"] != j["clip"] {
                    return fail("sample.actor.clip: must equal clip or be omitted");
                }
                a["clip"] = j["clip"].clone();
            }
            for k in NOT_EVALUATED {
                if !matches!(a[k], J::Null | J::Bool(false)) {
                    crate::system::adjusted(
                        &format!("actor.{k}"),
                        a[k].clone(),
                        J::Null,
                        "not_evaluated_in_sample",
                    );
                }
            }
            Some(a)
        }
    };
    let summary = if j["summary"] == J::Bool(true) {
        let c = &j["contact"];
        // contact-detect's defaults
        Some(Contact {
            ground: match &c["ground_y"] {
                J::Null => None,
                g => Some(g.f()?),
            },
            height: c["height_m"].opt_f(0.035)?,
            speed: c["speed_mps"].opt_f(0.6)?,
        })
    } else {
        if j["contact"] != J::Null {
            crate::system::adjusted("contact", j["contact"].clone(), J::Null, "summary_off");
        }
        None
    };
    let channels: Vec<Channel> = match &j["channels"] {
        J::Null if summary.is_some() => vec![],
        J::Null => vec![Channel::Pos],
        c => c.items()?.iter().map(Channel::parse).collect::<R<_>>()?,
    };
    let need_vel = channels
        .iter()
        .any(|c| matches!(c, Channel::Vel | Channel::Speed));
    let need_frame = channels
        .iter()
        .any(|c| matches!(c, Channel::Fwd | Channel::Up | Channel::Ypr));
    let (roles, roles_path) = match &actor {
        Some(a) if j["rig_roles"] == J::Null => (&a["rig_roles"], "sample.actor.rig_roles"),
        _ => (&j["rig_roles"], "sample.rig_roles"),
    };
    let nodes: Vec<Option<usize>> = j["bones"]
        .list()?
        .iter()
        .map(|b| Ok(m.id(b.s()?).ok()))
        .collect::<R<_>>()?;
    let body = if j["bones"] == J::Null || need_frame || *roles != J::Null || nodes.contains(&None)
    {
        Body::resolve(m, roles, roles_path)?
    } else {
        // every name is a node and no channel reads the character frame: no role is consulted
        Body::default()
    };
    let bones: Vec<(String, usize)> = if j["bones"] == J::Null {
        let limb_ends = |limbs: &[Option<crate::body::Limb>; 2], role: &str| {
            ["L", "R"]
                .into_iter()
                .zip(limbs)
                .filter_map(|(side, l)| Some((format!("{role}.{side}"), l.as_ref()?.end)))
                .collect::<Vec<_>>()
        };
        let found: Vec<_> = [
            ("pelvis", body.pelvis),
            ("chest", body.chest),
            ("head", body.head),
        ]
        .into_iter()
        .filter_map(|(k, v)| Some((k.to_owned(), v?)))
        .chain(limb_ends(&body.arms, "hand"))
        .chain(limb_ends(&body.legs, "foot"))
        .chain(body.tail.last().map(|&i| (m.names[i].clone(), i)))
        .collect();
        if found.is_empty() {
            return fail(
                "sample.bones: no default bones (the rig has no pelvis, chest, head, limb ends or tail); give bones",
            );
        }
        found
    } else {
        // node names (and `#index` refs) win, so requests that name nodes resolve as before
        j["bones"]
            .items()?
            .iter()
            .zip(&nodes)
            .enumerate()
            .map(|(i, (b, node))| {
                let name = b.s()?;
                let id = match node {
                    Some(id) => *id,
                    None => body.bone(m, name, &format!("sample.bones[{i}]"))?,
                };
                Ok((name.to_owned(), id))
            })
            .collect::<R<_>>()?
    };
    if bones.is_empty() && summary.as_ref().is_some_and(|c| c.ground.is_none()) {
        return fail("sample.bones: summary needs at least one bone to infer contact.ground_y");
    }
    let motion = match &actor {
        Some(a) => {
            let mut tl = Timeline::new(a, m).map_err(|e| format!("sample.actor: {e}"))?;
            tl.set_fps(m, fps);
            Motion::Actor(Box::new(tl))
        }
        None => Motion::Clip(m.clip(j["clip"].s()?)?),
    };
    let frames: Vec<usize> = if j["frames"] == J::Null || j["frames"] == st("all") {
        (0..=(motion.duration() * fps).round() as usize).collect()
    } else {
        j["frames"].items()?.iter().map(J::u).collect::<R<_>>()?
    };
    if let Motion::Clip(clip) = &motion
        && j["channels"] == J::Null
        && summary.is_none()
    {
        return legacy(m, clip, &bones, &frames, fps);
    }
    if summary.is_some() {
        if frames.is_empty() {
            return fail("sample.frames: summary needs at least one frame; got []");
        }
        if let Some(i) = frames.windows(2).position(|w| w[1] <= w[0]) {
            return fail(&format!(
                "sample.frames[{}]: summary needs increasing frames; got {} after {}",
                i + 1,
                frames[i + 1],
                frames[i]
            ));
        }
    }
    let duration = motion.duration();
    let half = 0.5 / fps;
    let mut rows = vec![];
    let mut tracks = vec![Vec::with_capacity(frames.len()); bones.len()];
    let mut ends = vec![Vec::new(); bones.len()];
    for (i, &f) in frames.iter().enumerate() {
        let t = f as f64 / fps;
        let (w, place) = motion.at(m, t);
        let pos: Vec<V> = bones.iter().map(|&(_, id)| place.pt(w[id].1)).collect();
        // central difference over one frame, one-sided at the clip ends
        let vel: Vec<V> = if need_vel {
            let (t0, t1) = ((t - half).clamp(0., duration), (t + half).min(duration));
            let ((w0, p0), (w1, p1)) = (motion.at(m, t0), motion.at(m, t1));
            bones
                .iter()
                .map(|&(_, id)| {
                    if t1 > t0 {
                        (p1.pt(w1[id].1) - p0.pt(w0[id].1)) * (1. / (t1 - t0))
                    } else {
                        V::default()
                    }
                })
                .collect()
        } else {
            vec![]
        };
        for (b, &(_, id)) in bones.iter().enumerate() {
            if summary.is_some() {
                tracks[b].push(pos[b]);
                if i < 2 || i + 2 >= frames.len() {
                    ends[b].push(place.mul(w[id]).decomp().q);
                }
            }
            if channels.is_empty() {
                continue;
            }
            let carried = if need_frame {
                body.carried(m, &w, id).map(|v| place.dir(v).unit())
            } else {
                [V::default(); 3]
            };
            let mut row = vec![num(f), num(b)];
            for c in &channels {
                let (vals, k): (Vec<f64>, f64) = match c {
                    Channel::Pos => (pos[b].a().to_vec(), 1e3),
                    Channel::Fwd => (carried[0].a().to_vec(), 1e3),
                    Channel::Up => (carried[2].a().to_vec(), 1e3),
                    Channel::Ypr => (ypr(&body, carried).to_vec(), 1e1),
                    Channel::Vel => (vel[b].a().to_vec(), 1e2),
                    Channel::Speed => (vec![vel[b].len()], 1e2),
                };
                row.extend(vals.into_iter().map(|x| fixed(x, k)));
            }
            rows.push(J::Arr(row));
        }
        tick()?
    }
    let space = match &motion {
        Motion::Clip(_) => "model",
        Motion::Actor(_) => "world",
    };
    let mut out = obj([
        ("space", st(space)),
        ("fps", J::Num(fps)),
        ("bones", arr(bones.iter().map(|(k, _)| st(k)))),
        (
            "resolved",
            arr(bones.iter().map(|&(_, id)| st(&m.names[id]))),
        ),
    ]);
    if !channels.is_empty() {
        out["cols"] = arr(["f", "b"]
            .into_iter()
            .chain(channels.iter().flat_map(|c| c.cols().iter().copied()))
            .map(st));
        out["rows"] = arr(rows);
    }
    if let Some(c) = &summary {
        out["summary"] = summarize(&tracks, &ends, &frames, fps, c);
    }
    Ok(out)
}

/// The array of `{bone: [x,y,z]}` per frame, model space, full precision (the original reply).
fn legacy(m: &Model, clip: &Clip, bones: &[(String, usize)], frames: &[usize], fps: f64) -> R<J> {
    let mut rows = vec![];
    for &f in frames {
        let w = m.world(&clip.pose(m, f as f64 / fps));
        let mut row = obj([]);
        for (k, id) in bones {
            row[k.as_str()] = nums(w[*id].1.a())
        }
        rows.push(row);
        tick()?
    }
    Ok(arr(rows))
}

/// [yaw, pitch, roll] deg of a carried [front, right, up] against the rest character frame:
/// q = R_up(yaw)·R_right(pitch)·R_front(roll), yaw+ toward the character's left, pitch+ nose up,
/// roll+ right side down.
fn ypr(body: &Body, [f, r, u]: [V; 3]) -> [f64; 3] {
    let (front, up) = (body.frame.front, body.frame.up);
    let left = -body.frame.right;
    let (x, z) = (f.dot(left), f.dot(front));
    if x.abs().max(z.abs()) < 1e-12 {
        // At either pole only the combined yaw and roll is observable.
        let yaw = r.dot(front).atan2(r.dot(body.frame.right));
        return [yaw.to_degrees(), 90. * f.dot(up).signum(), 0.];
    }
    [
        x.atan2(z),
        f.dot(up).clamp(-1., 1.).asin(),
        (-r.dot(up)).atan2(u.dot(up)),
    ]
    .map(f64::to_degrees)
}

/// Compare signed velocities in the same space, including reversals at equal speed.
fn seam(p: &[V], q: &[Q], frames: &[usize], fps: f64) -> [J; 4] {
    let n = p.len() - 1;
    let k = q.len() - 1;
    if n == 0 {
        return [const { J::Null }; 4];
    }
    let deg = |v: V| fixed(v.len().to_degrees(), 1e3);
    let mut gaps = [
        fixed((p[n] - p[0]).len(), 1e6),
        deg(rotation_vector(q[k] * q[0].inv())),
        J::Null,
        J::Null,
    ];
    if n >= 2 {
        let a = fps / (frames[1] - frames[0]) as f64;
        let b = fps / (frames[n] - frames[n - 1]) as f64;
        gaps[2] = fixed(((p[1] - p[0]) * a - (p[n] - p[n - 1]) * b).len(), 1e5);
        gaps[3] = deg(
            rotation_vector(q[1] * q[0].inv()) * a - rotation_vector(q[k] * q[k - 1].inv()) * b
        );
    }
    gaps
}

/// One row per bone over the sampled frames (increasing, at least one).
fn summarize(tracks: &[Vec<V>], ends: &[Vec<Q>], frames: &[usize], fps: f64, c: &Contact) -> J {
    // metres per frame interval ending at each sample; the first sample has none
    let steps: Vec<Vec<f64>> = tracks
        .iter()
        .map(|p| {
            std::iter::once(0.)
                .chain(
                    (1..p.len())
                        .map(|i| (p[i] - p[i - 1]).len() / (frames[i] - frames[i - 1]) as f64),
                )
                .collect()
        })
        .collect();
    let heights: Vec<Vec<f64>> = tracks
        .iter()
        .map(|p| p.iter().map(|v| v.1).collect())
        .collect();
    let contact = |b: usize, ground: Option<f64>| {
        crate::stages::contact_spans(&heights[b], &steps[b], fps, ground, c.height, c.speed)
    };
    // one ground for every bone: the lowest of the per-bone floors of contact-detect's rule
    let ground = c.ground.unwrap_or_else(|| {
        (0..tracks.len())
            .map(|b| contact(b, None).0)
            .fold(f64::INFINITY, f64::min)
    });
    let rows = tracks.iter().enumerate().map(|(b, p)| {
        let bound = |pick: fn(f64, f64) -> f64| {
            let e = p[1..].iter().fold(p[0], |e, v| {
                V(pick(e.0, v.0), pick(e.1, v.1), pick(e.2, v.2))
            });
            arr(e.a().map(|x| fixed(x, 1e3)))
        };
        let step = &steps[b];
        let path: f64 = (1..p.len()).map(|i| (p[i] - p[i - 1]).len()).sum();
        let peak = (1..p.len()).fold(None, |best: Option<usize>, i| match best {
            Some(k) if step[k] >= step[i] => Some(k),
            _ => Some(i),
        });
        let low = (1..p.len()).fold(0, |k, i| if p[i].1 < p[k].1 { i } else { k });
        let touching: Vec<usize> = frames
            .iter()
            .zip(contact(b, Some(ground)).1)
            .filter_map(|(&f, on)| on.then_some(f))
            .collect();
        let row = [
            num(b),
            bound(f64::min),
            bound(f64::max),
            fixed(path, 1e3),
            peak.map_or(J::Null, |i| fixed(step[i] * fps, 1e2)),
            peak.map_or(J::Null, |i| num(frames[i])),
            fixed(p[low].1, 1e3),
            num(frames[low]),
            st(&crate::gate::merge_frames(&touching)),
        ];
        arr(row.into_iter().chain(seam(p, &ends[b], frames, fps)))
    });
    obj([
        ("cols", arr(SUMMARY_COLS.map(st))),
        ("ground_y", fixed(ground, 1e3)),
        ("rows", arr(rows)),
    ])
}

/// `x` to the nearest 1/k, without negative zero.
fn fixed(x: f64, k: f64) -> J {
    let r = (x * k).round() / k;
    J::Num(if r == 0. { 0. } else { r })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_body() -> Body {
        let mut b = Body::default();
        b.frame.front = V(0., 0., 1.);
        b.frame.right = V(-1., 0., 0.);
        b.frame.up = V::Y;
        b
    }
    fn turned(axis: V, deg: f64, body: &Body) -> [f64; 3] {
        let (s, c) = (deg.to_radians() * 0.5).sin_cos();
        let q = crate::math::Q(axis * s, c);
        let fr = &body.frame;
        ypr(body, [q.rot(fr.front), q.rot(fr.right), q.rot(fr.up)])
    }
    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    #[test]
    fn ypr_signs_follow_the_character_frame() {
        let body = frame_body();
        // right-hand turns about up, right and front read back as +yaw, +pitch, +roll
        assert!(close(turned(V::Y, 30., &body), [30., 0., 0.]));
        assert!(close(turned(V(-1., 0., 0.), 20., &body), [0., 20., 0.]));
        assert!(close(turned(V(0., 0., 1.), 10., &body), [0., 0., 10.]));
    }

    #[test]
    fn ypr_preserves_the_combined_turn_at_both_poles() {
        let body = frame_body();
        let fr = &body.frame;
        for pitch in [-90_f64, 90.] {
            let q =
                Q::from_euler_zyx_deg(V(-pitch, 30., 0.)) * Q::from_euler_zyx_deg(V(0., 0., 10.));
            let angles = ypr(&body, [q.rot(fr.front), q.rot(fr.right), q.rot(fr.up)]);
            assert!(close(angles, [30. + pitch.signum() * 10., pitch, 0.]));
        }
    }

    #[test]
    fn seam_distinguishes_a_closed_pose_from_a_smooth_return() {
        let id = Q::default();
        let turn = Q::from_euler_zyx_deg(V(0., 30., 0.));
        let same = Q(-id.0, -id.1);
        let pos = [V::default(), V::Y, V::default()];
        let rot = [id, turn, same];
        let gaps = seam(&pos, &rot, &[0, 2, 6], 4.);
        assert_eq!(gaps, [J::Num(0.), J::Num(0.), J::Num(3.), J::Num(90.)]);
        let pair = seam(&pos[..2], &rot[..2], &[0, 2], 4.);
        assert_eq!(pair, [J::Num(1.), J::Num(30.), J::Null, J::Null]);
        assert!(
            seam(&pos[..1], &rot[..1], &[0], 4.)
                .iter()
                .all(|v| *v == J::Null)
        );
    }

    #[test]
    fn fixed_drops_negative_zero() {
        assert_eq!(fixed(-0.0001, 1e3).dump(), "0");
        assert_eq!(fixed(0.16049, 1e3).dump(), "0.16");
        assert_eq!(fixed(-1.25, 1e1).dump(), "-1.3");
    }
}
