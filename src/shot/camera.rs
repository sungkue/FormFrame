use super::camera_moves::{CameraMove, Framing, apply_moves, perlin1d};
use crate::{
    R, fail,
    json::*,
    math::*,
    model::Model,
    render_types::{LIGHT_FIELDS, Lights, NEAR, View},
};

#[derive(Clone, Copy)]
pub struct SubjectFrame {
    pub center: V,
    pub radius: f64,
    pub lo: V,
    pub hi: V,
    pub head: V,
    pub chest: V,
    pub hips: V,
    pub forward: V,
    pub shoulder_span: Option<(V, V)>,
    pub scene_frame: Option<(V, f64)>,
}

impl SubjectFrame {
    pub fn from_bounds(center: V, radius: f64) -> Self {
        let r = radius.max(0.01);
        let h = r * 1.4;
        Self {
            center,
            radius: r,
            lo: center - V(r * 0.5, h * 0.5, r * 0.5),
            hi: center + V(r * 0.5, h * 0.5, r * 0.5),
            head: center + V(0., 0.36 * h, 0.),
            chest: center + V(0., 0.14 * h, 0.),
            hips: center,
            forward: V(0., 0., 1.),
            shoulder_span: None,
            scene_frame: None,
        }
    }

    /// `body` = the actor's resolved body (`Timeline.body`), resolved once per actor per shot.
    pub fn from_actor(
        model: &Model,
        body: &crate::body::Body,
        world: &[M],
        place: M,
        lo: V,
        hi: V,
        shoulder: Option<&Self>,
    ) -> Self {
        let center = lo.lerp(hi, 0.5);
        let radius = (hi - center).len().max(0.01);
        let h = (hi.1 - lo.1).max(0.25);
        let find_pt = |rig_idx: Option<usize>, pats: &[&str], fallback: V| -> (Option<usize>, V) {
            if let Some(idx) = rig_idx
                && idx < world.len()
            {
                return (Some(idx), place.pt(world[idx].1));
            }
            for pat in pats {
                if let Some((idx, _)) = model
                    .names
                    .iter()
                    .enumerate()
                    .find(|(_, n)| n.to_ascii_lowercase().contains(pat))
                    && idx < world.len()
                {
                    return (Some(idx), place.pt(world[idx].1));
                }
            }
            (None, fallback)
        };
        let (hips_idx, hips) = find_pt(body.pelvis, &["hips", "pelvis", "root"], center);
        let (_, head) = find_pt(
            body.head.or(body.neck.first().copied()),
            &["head", "neck"],
            V(center.0, lo.1 + 0.88 * h, center.2),
        );
        let spine = |i: usize| body.spine.get(i).copied();
        let (_, chest) = find_pt(
            body.chest.or(spine(2)).or(spine(1)).or(spine(0)),
            &["upperchest", "chest", "spine2", "spine1", "spine"],
            V(center.0, lo.1 + 0.65 * h, center.2),
        );
        // no hips node: the model's +Z front, turned by the actor's placement like any bone axis
        let hips_z = place.dir(hips_idx.map_or(V(0., 0., 1.), |idx| world[idx].0[2]));
        let mut old = hips_z;
        old.1 = 0.;
        // Default = no labels and no votes: nothing was measured, so the hips axis stays.
        let measured = (body.frame.src != crate::body::Src::Default)
            .then(|| {
                let w = crate::model::World {
                    nodes: world.to_vec(),
                    morph: Default::default(),
                };
                let mut f = place.dir(body.heading(model, &w)[0]);
                f.1 = 0.;
                f
            })
            .filter(|f| f.len() > 1e-4)
            .map(V::unit);
        // I21: the hips axis is kept when it lies within 60 deg of horizontal (relative, so bone and
        // actor scale do not count) and within 45 deg of the measured front.
        let keep_old = |new: V| {
            old.len() > 1e-4
                && old.len() >= 0.5 * hips_z.len()
                && old.unit().dot(new) >= std::f64::consts::FRAC_1_SQRT_2
        };
        let forward = match measured {
            Some(new) if !keep_old(new) => new,
            _ if old.len() > 1e-4 => old.unit(),
            _ => V(0., 0., 1.),
        };
        Self {
            center,
            radius,
            lo,
            hi,
            head,
            chest,
            hips,
            forward,
            shoulder_span: shoulder.map(Self::shoulders),
            scene_frame: None,
        }
    }

    fn shoulders(&self) -> (V, V) {
        let half = 0.16 * (self.hi.1 - self.lo.1).max(0.25);
        (self.chest, V::Y.cross(self.forward).unit() * half)
    }

    pub(crate) fn at<'a>(
        j: &J,
        subject: usize,
        shoulder: Option<usize>,
        t: f64,
        bounds: &[(V, V)],
        scene: (V, V),
        actor: impl Fn(usize) -> (&'a Model, &'a crate::shot_beats::Timeline),
    ) -> R<Self> {
        let cam = &j["camera"];
        let selected = cam["subject_actor"] != J::Null || cam["shot_size"] != J::Null;
        let preset = selected
            || j["camera_keys"]
                .list()?
                .iter()
                .any(|k| k["shot_size"] != J::Null);
        let frame = |i: usize, other: Option<&Self>| {
            let (model, timeline) = actor(i);
            let (world, place) = timeline.at(model, t);
            let (lo, hi) = bounds
                .get(i)
                .copied()
                .filter(|(lo, hi)| preset && lo.0.is_finite() && hi.0.is_finite())
                .unwrap_or(scene);
            Self::from_actor(model, &timeline.body, &world, place, lo, hi, other)
        };
        let other = shoulder.map(|i| frame(i, None));
        let mut result = frame(subject, other.as_ref());
        // A later preset must not reframe earlier keys with no subject selection.
        if preset && !selected {
            result.scene_frame = Some(super::scene::bounds_sphere(scene.0.a(), scene.1.a()));
        }
        Ok(result)
    }
}

impl View {
    pub(crate) fn track(self, frame: usize, time: f64, unity: bool) -> J {
        let mut q = self.basis().decomp().q.a();
        if unity {
            q[2] = -q[2];
            q[3] = -q[3];
        }
        let v = |x| nums(track_vec(x, unity).a());
        let mut row = obj([
            ("frame", num(frame)),
            ("time_s", J::Num(time)),
            ("pos", v(self.eye)),
            ("target", v(self.target)),
            ("up", v(self.up)),
            ("rot_quat", nums(q)),
            ("fov_deg", J::Num(self.fov)),
            ("shake_offset", v(self.shake)),
        ]);
        if self.ortho {
            row["projection"] = st("ortho");
            row["ortho_scale"] = J::Num(self.h as f64 / self.focal);
        }
        row
    }
}

fn dir_from_angles(yaw_rad: f64, pitch_rad: f64) -> V {
    V(
        yaw_rad.sin() * pitch_rad.cos(),
        pitch_rad.sin(),
        yaw_rad.cos() * pitch_rad.cos(),
    )
}

fn angles_from_offset(offset: V) -> (f64, f64, f64) {
    let d = offset.len().max(1e-6);
    let u = offset * (1.0 / d);
    let pitch = if u.1.abs() > 0.999999 {
        offset.1.atan2(offset.0.hypot(offset.2))
    } else {
        u.1.asin()
    };
    let yaw = u.0.atan2(u.2);
    (yaw.to_degrees(), pitch.to_degrees(), d)
}

type ShotSize = (&'static str, [&'static str; 2], f64, f64, f64, f64, f64);

/// Built-in `shot_size` framings: name; target = anchor `from` lerped toward anchor `to` by `t`
/// (subject head, chest, hips or center); frame height as a multiple of the subject height (at
/// least 0.25 m); vertical fov; yaw from the subject's facing; pitch (degrees). The eye distance
/// is frame height / (2 tan(fov / 2)) / min(width / height, 1), at least 0.15 m.
/// `over_shoulder` is computed from the shoulder point instead.
const SHOT_SIZES: [ShotSize; 6] = [
    (
        "extreme_closeup",
        ["head", "head"],
        0.0,
        0.22,
        50.0,
        0.0,
        0.0,
    ),
    ("closeup", ["head", "chest"], 0.25, 0.38, 50.0, 8.0, 2.0),
    ("medium", ["chest", "hips"], 0.30, 0.72, 42.0, 12.0, 3.0),
    ("full", ["center", "center"], 0.0, 1.24, 38.0, 15.0, 4.0),
    ("wide", ["center", "center"], 0.0, 2.15, 32.0, 18.0, 6.0),
    (
        "low_angle_hero",
        ["chest", "hips"],
        0.45,
        1.32,
        34.0,
        20.0,
        -18.0,
    ),
];

/// What `camera.shot_size` `name` stands for (`SHOT_SIZES`), as `tool preset shot_size <name>` shows it.
pub(crate) fn shot_size_fields(name: &str) -> R<J> {
    let rule = match name {
        "over_shoulder" => Some(
            "eye behind and beside the shoulder of camera.shoulder_actor (side: shoulder_side), aimed at the subject's head",
        ),
        "first_person" => Some(
            "eye at the subject's head or eye bone; camera.attach_bone, local_offset, forward_axis and fov_deg set it",
        ),
        _ => None,
    };
    if let Some(rule) = rule {
        return Ok(obj([("rule", st(rule))]));
    }
    let &(_, [from, to], t, frame_h, fov, yaw, pitch) = SHOT_SIZES
        .iter()
        .find(|s| s.0 == name)
        .ok_or("unknown shot_size")?;
    Ok(obj([
        (
            "target",
            obj([("from", st(from)), ("to", st(to)), ("t", J::Num(t))]),
        ),
        ("frame_height_x_subject_height", J::Num(frame_h)),
        ("fov_deg", J::Num(fov)),
        ("yaw_from_facing_deg", J::Num(yaw)),
        ("pitch_deg", J::Num(pitch)),
        (
            "distance",
            st("frame height / (2 tan(fov_deg / 2)) / min(width / height, 1), at least 0.15 m"),
        ),
    ]))
}

fn shot_size_defaults(
    size: &str,
    subject: &SubjectFrame,
    aspect: f64,
    shoulder_side: &str,
) -> R<(V, f64, f64, f64, f64)> {
    let h_subj = (subject.hi.1 - subject.lo.1).max(0.25);
    let mut base_yaw = subject.forward.0.atan2(subject.forward.2).to_degrees();
    let (target, fh, fov, rel_yaw, pitch): (V, f64, f64, f64, f64) = match size {
        "over_shoulder" => {
            let side = if shoulder_side == "left" { -1.0 } else { 1.0 };
            let (chest, half) = subject.shoulder_span.unwrap_or_else(|| subject.shoulders());
            let sp = chest + half * side;
            let tgt = subject.head;
            let fwd = {
                let d = tgt - sp;
                if d.len() > 1e-4 {
                    d.unit()
                } else {
                    subject.forward
                }
            };
            let right_s = fwd.cross(V::Y).unit();
            let right_s = if right_s.len() > 1e-4 {
                right_s
            } else {
                V(1.0, 0.0, 0.0)
            };
            let eye_os = sp - fwd * (0.48 * h_subj)
                + right_s * (side * 0.26 * h_subj)
                + V::Y * (0.06 * h_subj);
            let (yaw_os, pitch_os, d_os) = angles_from_offset(eye_os - tgt);
            return Ok((tgt, d_os.max(0.15), 45.0, yaw_os, pitch_os));
        }
        other => {
            let Some(&(_, [from, to], t, frame_h, fov, yaw, pitch)) =
                SHOT_SIZES.iter().find(|s| s.0 == other)
            else {
                return fail(&format!("unknown shot_size '{other}'"));
            };
            let anchor = |name: &str| match name {
                "head" => subject.head,
                "chest" => subject.chest,
                "hips" => subject.hips,
                _ => subject.center,
            };
            let target = if from == to {
                anchor(from)
            } else {
                anchor(from).lerp(anchor(to), t)
            };
            (target, frame_h * h_subj, fov, yaw, pitch)
        }
    };
    let d = (fh / (2.0 * (0.5 * fov.to_radians()).tan()) / aspect.min(1.0)).max(0.15);
    base_yaw += rel_yaw;
    Ok((target, d, fov, base_yaw, pitch))
}

/// `near_clip` of a camera block or key in meters, or `default` when omitted. The floor is the
/// renderer's own `NEAR`; there is no ceiling because with reversed-Z and an infinite far plane the
/// near plane only culls and costs no depth precision.
pub(crate) fn near_clip(j: &J, default: f64) -> R<f64> {
    let near = j["near_clip"].opt_f(default)?;
    if near < NEAR {
        return fail(&format!("near_clip must be at least {NEAR} m, got {near}"));
    }
    Ok(near)
}

/// Where a camera key puts the eye: a world point, or angles and distance around the key's target.
#[derive(Clone, Copy)]
enum Eye {
    At(V),
    Orbit { yaw: f64, pitch: f64, distance: f64 },
}

/// Camera values at one key. `camera` is applied to the defaults first, then every key in order,
/// so a field a key omits keeps the previous key's value.
#[derive(Clone, Copy)]
struct CameraState<'j> {
    target: V,
    eye: Eye,
    fov: f64,
    up: V,
    roll: f64,
    ortho_scale: f64,
    projection: &'j str,
    screen_offset: [f64; 2],
    near: f64,
    shoulder_side: &'j str,
    shoulder_orbit: Option<[bool; 3]>,
}

impl<'j> CameraState<'j> {
    fn eye(self) -> V {
        match self.eye {
            Eye::At(p) => p,
            Eye::Orbit {
                yaw,
                pitch,
                distance,
            } => self.target + dir_from_angles(yaw.to_radians(), pitch.to_radians()) * distance,
        }
    }

    /// `self` with the fields `key` names. `shot_size` first resets target, eye and fov to its framing.
    fn apply(
        mut self,
        key: &'j J,
        subject: &SubjectFrame,
        aspect: f64,
        point: &mut impl FnMut(&J, &str) -> R<V>,
    ) -> R<Self> {
        let previous_side = self.shoulder_side;
        self.shoulder_side = key["shoulder_side"].s().unwrap_or(previous_side);
        let preset = key["shot_size"].s().ok();
        let switch_side = self.shoulder_orbit.is_some() && self.shoulder_side != previous_side;
        if preset.is_some() || switch_side {
            let size = preset.unwrap_or("over_shoulder");
            let (target, mut distance, fov, mut yaw, mut pitch) =
                shot_size_defaults(size, subject, aspect, self.shoulder_side)?;
            if preset.is_some() {
                self.target = target;
                self.fov = fov;
                self.shoulder_orbit = (size == "over_shoulder").then_some([false; 3]);
            } else if let (
                Some(keep),
                Eye::Orbit {
                    yaw: y,
                    pitch: p,
                    distance: d,
                },
            ) = (self.shoulder_orbit, self.eye)
            {
                if keep[0] {
                    yaw = y;
                }
                if keep[1] {
                    pitch = p;
                }
                if keep[2] {
                    distance = d;
                }
            }
            self.eye = Eye::Orbit {
                yaw,
                pitch,
                distance,
            };
        }
        let previous_target = self.target;
        if key["target"] != J::Null {
            self.target = point(&key["target"], "camera.target")?;
        }
        if key["pos"] != J::Null {
            self.eye = Eye::At(point(&key["pos"], "camera.pos")?);
            self.shoulder_orbit = None;
        } else if ["yaw_deg", "pitch_deg", "distance"]
            .iter()
            .any(|k| key[*k] != J::Null)
        {
            let (yaw, pitch, distance) = match self.eye {
                Eye::Orbit {
                    yaw,
                    pitch,
                    distance,
                } => (yaw, pitch, distance),
                Eye::At(p) => angles_from_offset(p - previous_target),
            };
            if let Some(keep) = &mut self.shoulder_orbit {
                for (i, name) in ["yaw_deg", "pitch_deg", "distance"].iter().enumerate() {
                    keep[i] |= key[*name] != J::Null;
                }
            }
            let distance = key["distance"].opt_f(distance)?;
            if distance <= 0. {
                return fail("camera distance must be positive");
            }
            self.eye = Eye::Orbit {
                yaw: key["yaw_deg"].opt_f(yaw)?,
                pitch: key["pitch_deg"].opt_f(pitch)?,
                distance,
            };
        }
        self.fov = key["fov_deg"].opt_f(self.fov)?;
        if key["up"] != J::Null {
            self.up = key["up"].numbers::<3>()?.into();
        }
        self.roll = key["roll_deg"].opt_f(self.roll)?;
        self.ortho_scale = key["ortho_scale"].opt_f(self.ortho_scale)?;
        if self.ortho_scale <= 0. {
            return fail("ortho_scale must be positive");
        }
        self.projection = key["projection"].s().unwrap_or(self.projection);
        if key["screen_offset"] != J::Null {
            self.screen_offset = key["screen_offset"].numbers::<2>()?;
        }
        self.near = near_clip(key, self.near)?;
        Ok(self)
    }

    /// The camera `u` of the way from key `self` to key `b`. `orbit` swings the eye through
    /// angles around the target instead of a straight line; it needs both eyes placed by angles.
    fn lerp(self, b: Self, u: f64, orbit: bool) -> Self {
        let mix = |x: f64, y: f64| x + (y - x) * u;
        let target = self.target.lerp(b.target, u);
        let eye = match (self.eye, b.eye) {
            (
                Eye::Orbit {
                    yaw: ya,
                    pitch: pa,
                    distance: da,
                },
                Eye::Orbit {
                    yaw: yb,
                    pitch: pb,
                    distance: db,
                },
            ) if orbit => {
                target
                    + dir_from_angles(mix(ya, yb).to_radians(), mix(pa, pb).to_radians())
                        * mix(da, db)
            }
            _ => self.eye().lerp(b.eye(), u),
        };
        Self {
            target,
            eye: Eye::At(eye),
            fov: mix(self.fov, b.fov),
            up: Q::default()
                .slerp(Q::arc(self.up, b.up), u)
                .rot(self.up.unit()),
            roll: mix(self.roll, b.roll),
            ortho_scale: mix(self.ortho_scale, b.ortho_scale),
            projection: self.projection,
            screen_offset: [
                mix(self.screen_offset[0], b.screen_offset[0]),
                mix(self.screen_offset[1], b.screen_offset[1]),
            ],
            near: mix(self.near, b.near),
            shoulder_side: self.shoulder_side,
            shoulder_orbit: self.shoulder_orbit,
        }
    }
}

/// `auto`: the auto-camera framing that replaces the default start (only when `shot.auto` leaves the camera open).
/// `moves`: parsed `camera.move` (stage 4b, after `dolly_zoom`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate_camera(
    j: &J,
    frame: f64,
    fps: f64,
    subject: &SubjectFrame,
    follow: V,
    w: usize,
    h: usize,
    auto: Option<&Framing>,
    moves: &[CameraMove],
) -> R<View> {
    evaluate_posed_camera(j, frame, fps, subject, follow, w, h, auto, moves, &|_| None)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate_posed_camera(
    j: &J,
    frame: f64,
    fps: f64,
    subject: &SubjectFrame,
    follow: V,
    w: usize,
    h: usize,
    auto: Option<&Framing>,
    moves: &[CameraMove],
    pose: &dyn Fn(usize) -> Option<(crate::model::World, M)>,
) -> R<View> {
    let keys = j["camera_keys"].list()?;
    let cam = &j["camera"];
    let aspect = (w.max(1) as f64) / (h.max(1) as f64);
    let (center, radius) = subject
        .scene_frame
        .unwrap_or((subject.center, subject.radius));
    let mut start = CameraState {
        target: center,
        eye: Eye::Orbit {
            yaw: 0.,
            pitch: 0.,
            distance: radius * 3.5 * (h as f64 / w.max(1) as f64).max(1.),
        },
        fov: j["fov_deg"].opt_f(38.)?,
        up: V::Y,
        roll: 0.,
        ortho_scale: radius * 2.5,
        projection: "perspective",
        screen_offset: [0.; 2],
        near: NEAR,
        shoulder_side: "right",
        shoulder_orbit: None,
    };
    if let Some(fr) = auto {
        start.target = fr.target;
        start.eye = Eye::Orbit {
            yaw: fr.yaw_deg,
            pitch: fr.pitch_deg,
            distance: fr.distance,
        };
        start.fov = fr.fov_deg;
        start.screen_offset = fr.screen_offset;
    }
    // Both ends of a key span follow the current actor pose. Frozen binds already arrived as arrays.
    let mut poses = std::collections::BTreeMap::new();
    let mut point = |value: &J, field: &str| -> R<V> {
        match crate::bind::parse_pos(value, field)? {
            crate::bind::Pos::At(p) => Ok(p),
            crate::bind::Pos::Bound(b) => {
                let (world, place) = poses
                    .entry(b.actor)
                    .or_insert_with(|| pose(b.actor))
                    .as_ref()
                    .ok_or_else(|| format!("{field}: no actor {}", b.actor))?;
                if b.bone.is_some_and(|i| i >= world.len()) {
                    return fail(&format!("{field}: bone out of range for actor {}", b.actor));
                }
                Ok(crate::bind::point(&b, world, *place, None))
            }
        }
    };
    let start = start.apply(cam, subject, aspect, &mut point)?;
    let now = if keys.is_empty() {
        start
    } else {
        let next = keys.partition_point(|k| k["frame"].u().unwrap() as f64 <= frame);
        let (ia, ib) = (next.saturating_sub(1), next.min(keys.len() - 1));
        let mut a = start;
        for key in &keys[..=ia] {
            a = a.apply(key, subject, aspect, &mut point)?;
        }
        let b = if ib > ia {
            a.apply(&keys[ib], subject, aspect, &mut point)?
        } else {
            a
        };
        let (l, r) = (keys[ia]["frame"].u()? as f64, keys[ib]["frame"].u()? as f64);
        let u = if r > l {
            crate::timeline::ease(&keys[ia]["curve"], ((frame - l) / (r - l)).clamp(0.0, 1.0))?
        } else {
            0.
        };
        a.lerp(b, u, keys[ia]["orbit"] == J::Bool(true))
    };
    let (mut target, mut eye, mut fov, mut up) = (now.target, now.eye(), now.fov, now.up);
    let (scale, projection, screen_offset) = (now.ortho_scale, now.projection, now.screen_offset);

    // Stage 3: Parametric spherical orbit_arc
    let oa = &cam["orbit_arc"];
    if *oa != J::Null {
        let sf = oa["start_frame"].opt_f(0.0)?;
        let ef = oa["end_frame"].opt_f(sf)?;
        let raw_u = if ef > sf {
            ((frame - sf) / (ef - sf)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let u = crate::timeline::ease(&oa["curve"], raw_u)?;
        let (cur_yaw, cur_pitch, cur_dist) = angles_from_offset(eye - target);
        let yaw0 = oa["yaw_start_deg"].opt_f(cur_yaw)?;
        let yaw1 = oa["yaw_end_deg"].opt_f(yaw0)?;
        let p0 = oa["pitch_start_deg"].opt_f(oa["pitch_deg"].opt_f(cur_pitch)?)?;
        let p1 = oa["pitch_end_deg"].opt_f(oa["pitch_deg"].opt_f(p0)?)?;
        let d = oa["distance"].opt_f(cur_dist)?;
        if d <= 0. {
            return fail("orbit_arc distance must be positive");
        }
        let yaw = (yaw0 + (yaw1 - yaw0) * u).to_radians();
        let pitch = (p0 + (p1 - p0) * u).to_radians();
        eye = target + dir_from_angles(yaw, pitch) * d;
    }

    // Stage 4: Vertigo dolly_zoom keeping projected half-height h_ref constant
    let dz = &cam["dolly_zoom"];
    if *dz != J::Null {
        let sf = dz["start_frame"].opt_f(0.0)?;
        let ef = dz["end_frame"].opt_f(sf)?;
        let raw_u = if ef > sf {
            ((frame - sf) / (ef - sf)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let u = crate::timeline::ease(&dz["curve"], raw_u)?;
        let fov0 = dz["fov_start_deg"].f()?;
        let fov1 = dz["fov_end_deg"].f()?;
        let d0 = (eye - target).len().max(0.05);
        let h_ref = d0 * (0.5 * fov0.to_radians()).tan();
        fov = fov0 + (fov1 - fov0) * u;
        let d_new = h_ref / (0.5 * fov.to_radians()).tan().max(1e-6);
        eye = target + (eye - target).unit() * d_new;
    }

    // Stage 4b: camera.move
    (eye, target) = apply_moves(moves, eye, target, frame, fps, subject)?;

    if !matches!(projection, "perspective" | "ortho") {
        return fail("camera projection must be 'perspective' or 'ortho'");
    }

    // roll_deg banks the camera about its view axis: positive tilts its up toward its right
    if now.roll != 0. {
        let back0 = (eye - target).unit();
        let right0 = up.cross(back0).unit();
        if right0.len() >= 0.99 {
            let (s, c) = now.roll.to_radians().sin_cos();
            up = back0.cross(right0) * c + right0 * s;
        }
    }

    // Follow offset applied in world space before framing screen_offset and breathing
    eye = eye + follow;
    target = target + follow;

    // Stage 5: Composition screen_offset ([ox, oy] in -1..=1 NDC half-extents)
    if screen_offset[0].abs() > 1e-12 || screen_offset[1].abs() > 1e-12 {
        let back0 = (eye - target).unit();
        let right0 = up.cross(back0).unit();
        if right0.len() >= 0.99 {
            let up0 = back0.cross(right0);
            let d = (eye - target).len();
            let half_h = if projection == "ortho" {
                scale * 0.5
            } else {
                d * (0.5 * fov.to_radians()).tan()
            };
            let half_w = half_h * aspect;
            let shift = right0 * (screen_offset[0] * half_w) + up0 * (screen_offset[1] * half_h);
            target = target - shift;
            if projection == "ortho" {
                eye = eye - shift;
            } else {
                // Rotate the whole basis so a diagonal shift preserves both NDC coordinates.
                up = Q::arc(back0, eye - target).rot(up0);
            }
        }
    }

    let stable_eye = eye;

    // Stage 6: Low-frequency deterministic Perlin handheld_drift (separate from high-freq impact shake)
    let drift = if j["handheld_drift"] != J::Null {
        &j["handheld_drift"]
    } else {
        &cam["handheld_drift"]
    };
    if *drift != J::Null && *drift != J::Bool(false) {
        let amp = drift["amplitude"].opt_f(0.015)?;
        let rot_deg = drift["rot_deg"].opt_f(0.45)?;
        let freq = drift["frequency_hz"].opt_f(0.42)?;
        let seed = drift["seed"].opt_u(13)? as u32;
        let tremor = drift["tremor"].opt_f(0.)?;
        let look = drift["look"].f().ok();
        // a slow sway plus, at `tremor` of its size, a 5.7x faster shake
        let n = |x: f64, k: u32| {
            let sway = perlin1d(x, seed.wrapping_add(k));
            if tremor == 0. {
                sway
            } else {
                sway + tremor * perlin1d(x * 5.7, seed.wrapping_add(k + 8))
            }
        };
        let x = frame / fps.max(1.0) * freq;
        let nx = n(x, 1);
        let ny = n(x * 0.87 + 3.1, 2);
        let nz = n(x * 0.65 + 7.7, 3);
        let r_ang = n(x * 0.73 + 11.3, 4) * rot_deg.to_radians();

        let b0 = (eye - target).unit();
        let r0 = up.cross(b0).unit();
        if r0.len() >= 0.99 {
            let u0 = b0.cross(r0);
            let delta = r0 * (nx * amp) + u0 * (ny * amp) + b0 * (nz * amp * 0.5);
            // without `look` the aim point follows 35 % of the eye's shift; with it, it wanders on its own
            target = target
                + match look {
                    None => delta * 0.35,
                    Some(k) => {
                        (r0 * n(x * 0.79 + 19.1, 5) + u0 * n(x * 0.91 + 23.7, 6))
                            * (k * (eye - target).len())
                    }
                };
            eye = eye + delta;
            let (s_r, c_r) = r_ang.sin_cos();
            up = (u0 * c_r + r0 * s_r).unit();
        }
    }

    // Today's object and the non-kick array entries; kicks (`Kick::routes`) apply in `Views::shoot`.
    let shakes: &[J] = match &j["shake"] {
        J::Arr(entries) => entries.as_slice(),
        J::Null => &[],
        one => std::slice::from_ref(one),
    };
    for shake in shakes.iter().filter(|s| !crate::vfx::Kick::routes(s)) {
        let t = frame - shake["frame"].u()? as f64;
        let len = shake["duration_f"].u()? as f64;
        if t >= 0. && t < len {
            eye = eye
                + V((t * 2.31 + 1.).sin(), (t * 3.7).cos(), 0.)
                    * (shake["amplitude"].f()? * (1. - t / len))
        }
    }

    let back = (eye - target).unit();
    let right = up.cross(back).unit();
    if right.len() < 0.99 {
        return fail(&format!(
            "camera at frame {frame} has no view basis: pos {:?}, target {:?}, up {:?} (pos equals target, or up is parallel to target - pos)",
            eye.a(),
            target.a(),
            up.a()
        ));
    }
    if !(1.0..179.0).contains(&fov) {
        return fail(&format!(
            "camera fov_deg at frame {frame} is {fov}, accepted 1..179 (fov_deg, camera.fov_deg, camera_keys[].fov_deg)"
        ));
    }
    let near = now.near;
    let distance = (eye - target).len();
    Ok(View {
        target,
        shake: eye - stable_eye,
        fov,
        lights: None,
        eye,
        right,
        up: back.cross(right),
        back,
        focal: if projection == "ortho" {
            h as f64 / scale
        } else {
            0.5 * h as f64 / (0.5 * fov.to_radians()).tan()
        },
        w,
        h,
        focus: distance,
        aperture: 0.,
        ortho: projection == "ortho",
        near,
        // `fit_depth` widens the empty range to the subject's bounds
        range: [f64::INFINITY, f64::NEG_INFINITY],
        actor_range: [0.; 2],
    }
    .fit_depth(subject.center, subject.radius, 0.0))
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn camera(
    j: &J,
    frame: f64,
    fps: f64,
    center: V,
    radius: f64,
    follow: V,
    w: usize,
    h: usize,
    moves: &[CameraMove],
) -> R<View> {
    let subject = SubjectFrame::from_bounds(center, radius);
    evaluate_camera(j, frame, fps, &subject, follow, w, h, None, moves)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn look_at(
    eye: V,
    target: V,
    up: V,
    fov: f64,
    near: f64,
    center: V,
    radius: f64,
    w: usize,
    h: usize,
) -> R<View> {
    let back = (eye - target).unit();
    let mut right = up.cross(back);
    if right.len() < 1e-4 {
        right = back.perp();
    } else {
        right = right.unit();
    }
    if right.len() < 0.99 {
        return fail(&format!(
            "follow_actor chase camera has no view basis: eye {:?} equals its look target {:?} (chase_offset and look_offset give the same point)",
            eye.a(),
            target.a()
        ));
    }
    let distance = (eye - target).len().max(NEAR);
    Ok(View {
        target,
        shake: V::default(),
        fov,
        lights: None,
        eye,
        right,
        up: back.cross(right),
        back,
        focal: 0.5 * h as f64 / (0.5 * fov.to_radians()).tan(),
        w,
        h,
        focus: distance,
        aperture: 0.,
        ortho: false,
        near,
        range: [f64::INFINITY, f64::NEG_INFINITY],
        actor_range: [0.; 2],
    }
    .fit_depth(center, radius, 0.0))
}

#[derive(Clone, Debug)]
pub(crate) struct FirstPersonConfig {
    pub active: bool,
    pub show_gizmo: bool,
    pub attach_bone: Option<String>,
    pub local_offset: Option<[f64; 3]>,
    pub forward_axis: Option<V>,
    pub fov_deg: f64,
    pub near_clip: f64,
    pub cull_self_head: bool,
    pub hide_meshes: Vec<String>,
    pub gizmo_frustum_len: f64,
    pub gizmo_gaze_len: f64,
}

fn parse_axis_vec(v: &J) -> R<Option<V>> {
    if *v == J::Null {
        return Ok(None);
    }
    if let Ok(s) = v.s() {
        let dir = match s {
            "+X" | "+x" | "x" => V(1., 0., 0.),
            "-X" | "-x" => V(-1., 0., 0.),
            "+Y" | "+y" | "y" => V(0., 1., 0.),
            "-Y" | "-y" => V(0., -1., 0.),
            "+Z" | "+z" | "z" => V(0., 0., 1.),
            "-Z" | "-z" => V(0., 0., -1.),
            _ => return fail("forward_axis string must be +X/-X/+Y/-Y/+Z/-Z"),
        };
        return Ok(Some(dir));
    }
    let arr = v.numbers::<3>()?;
    let vec = V::from(arr);
    if vec.len() < 1e-6 {
        return fail("forward_axis vector cannot be zero");
    }
    Ok(Some(vec.unit()))
}

impl FirstPersonConfig {
    pub(crate) fn parse(j: &J) -> R<Self> {
        let cam = &j["camera"];
        let active = j["camera_mode"].s().ok() == Some("first_person")
            || cam["mode"].s().ok() == Some("first_person")
            || cam["shot_size"].s().ok() == Some("first_person");
        let show_val = if j["show_fp_camera"] != J::Null {
            &j["show_fp_camera"]
        } else {
            &cam["show_fp_camera"]
        };
        let show_obj = matches!(show_val, J::Obj(_)).then_some(show_val);
        let show_gizmo = !active && (show_val == &J::Bool(true) || show_obj.is_some());

        let src = show_obj.unwrap_or(cam);
        let attach_bone = src["attach_bone"]
            .s()
            .ok()
            .or_else(|| cam["attach_bone"].s().ok())
            .map(str::to_owned);
        let local_offset = if src["local_offset"] != J::Null {
            Some(src["local_offset"].numbers::<3>()?)
        } else if cam["local_offset"] != J::Null {
            Some(cam["local_offset"].numbers::<3>()?)
        } else {
            None
        };
        let forward_axis = if src["forward_axis"] != J::Null {
            parse_axis_vec(&src["forward_axis"])?
        } else {
            parse_axis_vec(&cam["forward_axis"])?
        };
        let fov_deg = src["fov_deg"]
            .f()
            .ok()
            .or_else(|| cam["fov_deg"].f().ok())
            .or_else(|| j["fov_deg"].f().ok())
            .unwrap_or(70.0);
        if !(1.0..179.0).contains(&fov_deg) {
            return fail(&format!(
                "first_person fov_deg is {fov_deg}, accepted 1..179 (show_fp_camera.fov_deg, camera.fov_deg, fov_deg)"
            ));
        }
        let near_clip = near_clip(cam, if active { 0.04 } else { NEAR })?;
        let cull_self_head = if cam["cull_self_head"] == J::Null {
            active
        } else {
            cam["cull_self_head"].flag()?
        };
        let mut hide_meshes = Vec::new();
        for hm in cam["hide_meshes"].list()? {
            hide_meshes.push(hm.s()?.to_lowercase());
        }
        let gizmo_frustum_len = src["frustum_len"].opt_f(0.65)?;
        let gizmo_gaze_len = src["gaze_len"].opt_f(1.4)?;
        if gizmo_frustum_len <= 0.01 || gizmo_gaze_len <= 0.01 {
            return fail("show_fp_camera lengths must be positive");
        }
        Ok(Self {
            active,
            show_gizmo,
            attach_bone,
            local_offset,
            forward_axis,
            fov_deg,
            near_clip,
            cull_self_head,
            hide_meshes,
            gizmo_frustum_len,
            gizmo_gaze_len,
        })
    }
}

pub(crate) fn resolve_fp_bone(m: &Model, cfg: &FirstPersonConfig) -> R<(usize, bool)> {
    if let Some(ref name) = cfg.attach_bone {
        let id = m.id(name)?;
        let low = name.to_ascii_lowercase();
        return Ok((id, low.contains("eye")));
    }
    let body = crate::body::Body::resolve(m, &J::Null, "rig_roles").unwrap_or_default();
    if let Some(&eye) = body.eyes.iter().flatten().min() {
        return Ok((eye, true));
    }
    if let Some(head) = body.head {
        return Ok((head, false));
    }
    if let Some(&neck) = body.neck.first() {
        return Ok((neck, false));
    }
    let rest = m.world(&m.rest);
    if let Some((idx, _)) = m
        .order
        .iter()
        .map(|&i| (i, rest[i].1.1))
        .max_by(|a, b| a.1.total_cmp(&b.1))
    {
        return Ok((idx, false));
    }
    fail("cannot resolve first-person attach bone")
}

pub(crate) fn fp_default_local_axes(m: &Model, bone: usize) -> (V, V) {
    let rest = m.world(&m.rest);
    let front_w = crate::model::facing(m, &rest, &J::Null).unwrap_or(V(0., 0., 1.));
    let fwd_w = V(front_w.0, 0., front_w.2);
    let fwd_w = if fwd_w.len() > 1e-4 {
        fwd_w.unit()
    } else {
        V(0., 0., 1.)
    };
    let local_fwd = rest[bone].inv_dir(fwd_w);
    let local_up = rest[bone].inv_dir(V::Y);
    (
        if local_fwd.len() > 1e-6 {
            local_fwd.unit()
        } else {
            V(0., 0., 1.)
        },
        if local_up.len() > 1e-6 {
            local_up.unit()
        } else {
            V::Y
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate_first_person(
    world: &[M],
    place: M,
    bone: usize,
    is_eye: bool,
    cfg: &FirstPersonConfig,
    default_local_fwd: V,
    default_local_up: V,
    center: V,
    radius: f64,
    w: usize,
    h: usize,
) -> R<View> {
    let bm = place.mul(world[bone]);
    let fwd_local = cfg.forward_axis.unwrap_or(default_local_fwd);
    let up_local = default_local_up;
    let fwd = bm.dir(fwd_local).unit();
    let mut up_w = bm.dir(up_local).unit();
    if up_w.cross(fwd).len() < 1e-4 {
        up_w = V::Y;
        if up_w.cross(fwd).len() < 1e-4 {
            up_w = V(1., 0., 0.);
        }
    }
    let back = -fwd;
    let right = up_w.cross(back).unit();
    let up = back.cross(right).unit();
    let eye = if let Some(off) = cfg.local_offset {
        bm.pt(V::from(off))
    } else if is_eye {
        bm.1 + fwd * 0.02
    } else {
        bm.1 + up * 0.08 + fwd * 0.05
    };
    let target = eye + fwd;
    let far = (radius * 8.0).max(24.0);
    let near = cfg.near_clip;
    Ok(View {
        target,
        shake: V::default(),
        fov: cfg.fov_deg,
        lights: None,
        eye,
        right,
        up,
        back,
        focal: 0.5 * h as f64 / (0.5 * cfg.fov_deg.to_radians()).tan(),
        w,
        h,
        focus: 1.0,
        aperture: 0.,
        ortho: false,
        near,
        range: [near, far],
        actor_range: [0.; 2],
    }
    .fit_depth(center, radius, 0.0))
}

pub(super) type FilteredTriangles = Vec<Option<Vec<[usize; 3]>>>;

pub(crate) fn compute_fp_cull_masks(
    m: &Model,
    attach_bone: usize,
    cull_self_head: bool,
    hide_meshes: &[String],
) -> (Vec<bool>, FilteredTriangles) {
    let n_meshes = m.meshes.len();
    let mut hide_submesh = vec![false; n_meshes];
    let mut filtered_tris = vec![None; n_meshes];
    if !cull_self_head && hide_meshes.is_empty() {
        return (hide_submesh, filtered_tris);
    }
    let body = crate::body::Body::resolve(m, &J::Null, "rig_roles").unwrap_or_default();
    let mut head_bones = std::collections::BTreeSet::new();
    if cull_self_head {
        head_bones.insert(attach_bone);
        if let Some(h) = body.head {
            head_bones.insert(h);
        }
        if let Some(&nk) = body.neck.first() {
            head_bones.insert(nk);
        }
        for &e in body.eyes.iter().flatten() {
            head_bones.insert(e);
        }
        for (idx, name) in m.names.iter().enumerate() {
            let low = crate::rig::strip_rig_prefix(name).to_ascii_lowercase();
            if [
                "head", "skull", "face", "eye", "hair", "helmet", "mask", "hat", "visor", "hood",
                "jaw", "brow", "lash", "teeth", "beard",
            ]
            .iter()
            .any(|kw| low.contains(kw))
            {
                head_bones.insert(idx);
            }
        }
        // Include all descendants of attach_bone and body.head
        let roots: Vec<usize> = std::iter::once(attach_bone).chain(body.head).collect();
        for &node in &m.order {
            if std::iter::successors(Some(node), |&p| m.parent[p]).any(|p| roots.contains(&p)) {
                head_bones.insert(node);
            }
        }
    }
    let mat_docs = m.doc["materials"].list().ok();
    let node_docs = m.doc["nodes"].items().ok();
    let mesh_docs = m.doc["meshes"].items().ok();
    for (mid, mesh) in m.meshes.iter().enumerate() {
        let mat_name = mesh
            .material
            .and_then(|id| mat_docs?.get(id))
            .and_then(|v| v["name"].s().ok())
            .unwrap_or("")
            .to_lowercase();
        let node_name = m.names[mesh.node].to_lowercase();
        let mesh_name = node_docs
            .and_then(|ns| ns.get(mesh.node))
            .and_then(|n| n["mesh"].u().ok())
            .and_then(|i| mesh_docs?.get(i))
            .and_then(|mm| mm["name"].s().ok())
            .unwrap_or("")
            .to_lowercase();
        if hide_meshes.iter().any(|pat| {
            [mat_name.as_str(), node_name.as_str(), mesh_name.as_str()]
                .iter()
                .any(|n| !n.is_empty() && n.contains(pat.as_str()))
        }) {
            hide_submesh[mid] = true;
            continue;
        }
        if !cull_self_head {
            continue;
        }
        if mesh.binds.is_empty() {
            if head_bones.contains(&mesh.node)
                || ["head", "mask", "helmet", "hair", "hat", "visor", "eye"]
                    .iter()
                    .any(|kw| {
                        node_name.contains(kw) || mesh_name.contains(kw) || mat_name.contains(kw)
                    })
            {
                hide_submesh[mid] = true;
            }
            continue;
        }
        if mesh.weights.len() == mesh.verts.len() && !mesh.verts.is_empty() {
            let mut v_head = Vec::with_capacity(mesh.verts.len());
            let mut head_vert_count = 0usize;
            for ws in &mesh.weights {
                let hw: f64 = ws
                    .iter()
                    .filter_map(|&(bi, w)| {
                        let bnode = mesh.binds.get(bi)?.0;
                        head_bones.contains(&bnode).then_some(w)
                    })
                    .sum();
                let is_h = hw >= 0.45;
                if is_h {
                    head_vert_count += 1;
                }
                v_head.push(is_h);
            }
            if head_vert_count * 2 >= mesh.verts.len() {
                hide_submesh[mid] = true;
            } else if head_vert_count > 0 {
                let kept: Vec<[usize; 3]> = mesh
                    .triangles
                    .iter()
                    .copied()
                    .filter(|&[a, b, c]| !(v_head[a] || v_head[b] || v_head[c]))
                    .collect();
                if kept.is_empty() {
                    hide_submesh[mid] = true;
                } else if kept.len() < mesh.triangles.len() {
                    filtered_tris[mid] = Some(kept);
                }
            }
        }
    }
    (hide_submesh, filtered_tris)
}

pub(crate) fn draw_fp_camera_gizmo(
    img: &mut crate::image::Image,
    third_view: View,
    fp_view: View,
    frustum_len: f64,
    gaze_len: f64,
) {
    let fwd = -fp_view.back;
    let aspect = (fp_view.w.max(1) as f64) / (fp_view.h.max(1) as f64);
    let tan_half = (0.5 * fp_view.fov.to_radians()).tan();
    let d_near = fp_view.near.max(0.04);
    let d_far = frustum_len.max(d_near + 0.05);
    let plane_corners = |d: f64| -> [V; 4] {
        let hh = d * tan_half;
        let hw = hh * aspect;
        let c = fp_view.eye + fwd * d;
        [
            c - fp_view.right * hw + fp_view.up * hh,
            c + fp_view.right * hw + fp_view.up * hh,
            c + fp_view.right * hw - fp_view.up * hh,
            c - fp_view.right * hw - fp_view.up * hh,
        ]
    };
    let nc = plane_corners(d_near);
    let fc = plane_corners(d_far);

    let clip_and_draw = |img: &mut crate::image::Image, p0: V, p1: V, col: [u8; 3], thick: bool| {
        let mut a = third_view.space(p0);
        let mut b = third_view.space(p1);
        let near = third_view.near.max(NEAR);
        if a.2 < near && b.2 < near {
            return;
        }
        if a.2 < near {
            let t = (near - a.2) / (b.2 - a.2);
            a = a.lerp(b, t);
        } else if b.2 < near {
            let t = (near - b.2) / (a.2 - b.2);
            b = b.lerp(a, t);
        }
        let pa = third_view.project(a);
        let pb = third_view.project(b);
        img.line((pa.0, pa.1), (pb.0, pb.1), col);
        if thick {
            img.line((pa.0 + 1.0, pa.1), (pb.0 + 1.0, pb.1), col);
            img.line((pa.0, pa.1 + 1.0), (pb.0, pb.1 + 1.0), col);
        }
    };

    let frustum_col = [0, 240, 255]; // High-contrast cyan
    let gaze_col = [255, 220, 0]; // Vivid gold
    let eye_col = [255, 50, 140]; // Magenta anchor dot

    for i in 0..4 {
        let j = (i + 1) % 4;
        clip_and_draw(img, nc[i], nc[j], frustum_col, false);
        clip_and_draw(img, fc[i], fc[j], frustum_col, true);
        clip_and_draw(img, fp_view.eye, fc[i], frustum_col, true);
    }
    let gaze_tip = fp_view.eye + fwd * gaze_len;
    clip_and_draw(img, fp_view.eye, gaze_tip, gaze_col, true);
    // Arrowhead barbs
    let barb_back = gaze_tip - fwd * (gaze_len * 0.12).min(0.14);
    let barb_r = fp_view.right * (gaze_len * 0.06).min(0.07);
    let barb_u = fp_view.up * (gaze_len * 0.06).min(0.07);
    clip_and_draw(img, gaze_tip, barb_back + barb_r, gaze_col, false);
    clip_and_draw(img, gaze_tip, barb_back - barb_r, gaze_col, false);
    clip_and_draw(img, gaze_tip, barb_back + barb_u, gaze_col, false);
    clip_and_draw(img, gaze_tip, barb_back - barb_u, gaze_col, false);

    let pe = third_view.space(fp_view.eye);
    if pe.2 >= third_view.near.max(NEAR) {
        let px = third_view.project(pe);
        for dy in -2..=2 {
            for dx in -2..=2 {
                img.put(
                    (px.0.round() as i32) + dx,
                    (px.1.round() as i32) + dy,
                    eye_col,
                );
            }
        }
    }
}

pub fn tracks_only(j: &J) -> bool {
    j["passes"].items().is_ok_and(|p| p.is_empty())
}

pub(crate) fn track_vec(v: V, unity: bool) -> V {
    if unity { V(v.0, v.1, -v.2) } else { v }
}

pub(super) fn light_track(l: Lights, frame: usize, time: f64, unity: bool) -> J {
    let mut row = obj([
        ("frame", num(frame)),
        ("time_s", J::Num(time)),
        ("ambient", nums(l.ambient.a())),
        ("exposure", J::Num(l.exposure)),
    ]);
    for (i, [dir, color, intensity]) in LIGHT_FIELDS.iter().copied().enumerate() {
        row[dir] = nums(track_vec(l.dir[i], unity).a());
        row[color] = nums(l.color[i].a());
        row[intensity] = J::Num(l.intensity[i]);
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shot_size_fields_describe_every_size() -> R<()> {
        for name in [
            "extreme_closeup",
            "closeup",
            "medium",
            "full",
            "wide",
            "low_angle_hero",
            "over_shoulder",
            "first_person",
        ] {
            shot_size_fields(name)?;
        }
        let closeup = shot_size_fields("closeup")?;
        assert!(closeup["fov_deg"] == J::Num(50.0));
        assert!(closeup["target"]["to"] == st("chest"));
        assert!(shot_size_fields("dutch").is_err());
        Ok(())
    }

    #[test]
    fn dolly_zoom_preserves_subject_screen_height() -> R<()> {
        let j = parse(
            br#"{
              "camera": {
                "shot_size": "full",
                "dolly_zoom": {"fov_start_deg": 28, "fov_end_deg": 70, "start_frame": 0, "end_frame": 20}
              }
            }"#,
        )?;
        let subject = SubjectFrame::from_bounds(V(0., 0.9, 0.), 1.0);
        let mut h_refs = Vec::new();
        for f in [0, 5, 10, 15, 20] {
            let v = evaluate_camera(
                &j,
                f as f64,
                30.0,
                &subject,
                V::default(),
                320,
                180,
                None,
                &[],
            )?;
            let d = (v.eye - v.target).len();
            h_refs.push(d * (0.5 * v.fov.to_radians()).tan());
        }
        for h in &h_refs {
            assert!(
                (*h - h_refs[0]).abs() < 1e-9,
                "dolly_zoom h_ref drifted: {h_refs:?}"
            );
        }
        assert!(h_refs.len() == 5);
        Ok(())
    }

    #[test]
    fn orbit_arc_and_screen_offset_math() -> R<()> {
        let j = parse(
            br#"{
              "camera": {
                "target": [0, 1, 0],
                "fov_deg": 90,
                "orbit_arc": {"yaw_start_deg": -60, "yaw_end_deg": 120, "pitch_deg": 10, "distance": 4.0, "start_frame": 0, "end_frame": 30},
                "screen_offset": [0.8, -0.8]
              }
            }"#,
        )?;
        let subject = SubjectFrame::from_bounds(V(0., 1., 0.), 1.0);
        for f in [0, 10, 20, 30] {
            let v = evaluate_camera(
                &j,
                f as f64,
                30.0,
                &subject,
                V::default(),
                320,
                240,
                None,
                &[],
            )?;
            let d = (v.eye - V(0., 1., 0.)).len();
            assert!((d - 4.0).abs() < 1e-9, "orbit_arc distance varied: {d}");
            let p_cam = v.space(V(0., 1., 0.));
            let px = v.project(p_cam);
            let ndc_x = 2.0 * px.0 / 320.0 - 1.0;
            let ndc_y = 1.0 - 2.0 * px.1 / 240.0;
            assert!(
                (ndc_x - 0.8).abs() < 1e-10,
                "screen_offset x mismatch: {ndc_x}"
            );
            assert!(
                (ndc_y + 0.8).abs() < 1e-10,
                "screen_offset y mismatch: {ndc_y}"
            );
        }
        Ok(())
    }

    #[test]
    fn handheld_drift_bounds() -> R<()> {
        let job = parse(br#"{"op":"shot","model":"actor.glb","output":"frame.png","frame":0,"camera":{"handheld_drift":{"tremor":1,"look":0.1}}}"#)?;
        crate::validate::request(&job)?;
        for (key, value) in [
            ("tremor", -0.01),
            ("tremor", 1.01),
            ("look", -0.01),
            ("look", 0.11),
        ] {
            let mut invalid = job.clone();
            invalid["camera"]["handheld_drift"][key] = J::Num(value);
            assert!(crate::validate::request(&invalid).is_err(), "{key}={value}");
        }
        Ok(())
    }

    #[test]
    fn handheld_drift_and_unity_track_export_parity() -> R<()> {
        let j = parse(
            br#"{
              "camera": {
                "shot_size": "medium",
                "screen_offset": [-0.25, 0.1],
                "handheld_drift": {"amplitude": 0.04, "rot_deg": 1.2, "frequency_hz": 0.5, "seed": 7}
              }
            }"#,
        )?;
        let subject = SubjectFrame::from_bounds(V(0., 0.9, 0.), 0.9);
        let v0 = evaluate_camera(&j, 0.0, 30.0, &subject, V::default(), 320, 240, None, &[])?;
        let v1 = evaluate_camera(&j, 15.0, 30.0, &subject, V::default(), 320, 240, None, &[])?;
        let v1_repeat =
            evaluate_camera(&j, 15.0, 30.0, &subject, V::default(), 320, 240, None, &[])?;
        assert_eq!(v1.eye.a(), v1_repeat.eye.a());
        assert!(
            (v0.eye - v1.eye).len() > 1e-4,
            "handheld_drift should smoothly move eye over time"
        );

        let at =
            |job: &J| evaluate_camera(job, 15., 30., &subject, V::default(), 320, 240, None, &[]);
        let mut hand = j.clone();
        hand["camera"]["handheld_drift"]["tremor"] = J::Num(0.);
        let zero = at(&hand)?;
        assert_eq!((zero.eye.a(), zero.target.a()), (v1.eye.a(), v1.target.a()));
        hand["camera"]["handheld_drift"]["tremor"] = J::Num(0.1);
        hand["camera"]["handheld_drift"]["look"] = J::Num(0.0042);
        let (a, b) = (at(&hand)?, at(&hand)?);
        assert_eq!((a.eye.a(), a.target.a()), (b.eye.a(), b.target.a()));
        assert!((a.eye - v1.eye).len() > 1e-6);
        hand["camera"]["handheld_drift"]["look"] = J::Num(0.);
        let fixed = at(&hand)?;
        hand["camera"]["handheld_drift"] = J::Bool(false);
        assert_eq!(fixed.target.a(), at(&hand)?.target.a());
        assert!((a.target - fixed.target).len() > 1e-6);

        let row = v1.track(15, 0.5, true);
        let q = Q::from(row["rot_quat"].numbers::<4>()?);
        assert!((q.rot(V(0., 0., 1.)) - track_vec(-v1.back, true)).len() < 1e-10);
        assert!((q.rot(V::Y) - track_vec(v1.up, true)).len() < 1e-10);
        Ok(())
    }
}
