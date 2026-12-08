use super::NEAR;
use crate::{
    R, fail,
    json::*,
    math::*,
    model::Model,
    render_types::{LIGHT_FIELDS, Lights},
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
    pub shoulder_pos: Option<V>,
    pub secondary_target: Option<V>,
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
            shoulder_pos: None,
            secondary_target: None,
        }
    }

    pub fn from_actor(
        model: &Model,
        world: &[M],
        place: M,
        lo: V,
        hi: V,
        secondary: Option<(V, V)>,
    ) -> Self {
        let center = lo.lerp(hi, 0.5);
        let radius = (hi - center).len().max(0.01);
        let h = (hi.1 - lo.1).max(0.25);
        let rig = crate::rig::HumanoidRigMap::resolve_humanoid(model);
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
        let (hips_idx, hips) = find_pt(rig.pelvis, &["hips", "pelvis", "root"], center);
        let (_, head) = find_pt(
            rig.head.or(rig.neck),
            &["head", "neck"],
            V(center.0, lo.1 + 0.88 * h, center.2),
        );
        let (_, chest) = find_pt(
            rig.chest.or(rig.spine2).or(rig.spine1).or(rig.spine),
            &["upperchest", "chest", "spine2", "spine1", "spine"],
            V(center.0, lo.1 + 0.65 * h, center.2),
        );
        let mut forward = hips_idx
            .filter(|&idx| idx < world.len())
            .map_or(V(0., 0., 1.), |idx| place.dir(world[idx].0[2]));
        forward.1 = 0.;
        let forward = if forward.len() > 1e-4 {
            forward.unit()
        } else {
            V(0., 0., 1.)
        };
        let (shoulder_pos, secondary_target) = if let Some((sp, st_pt)) = secondary {
            (Some(sp), Some(st_pt))
        } else {
            (None, None)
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
            shoulder_pos,
            secondary_target,
        }
    }
}

#[derive(Clone, Copy)]
pub struct View {
    pub target: V,
    pub shake: V,
    pub fov: f64,
    pub lights: Option<Lights>,
    pub eye: V,
    pub right: V,
    pub up: V,
    pub back: V,
    pub focal: f64,
    pub w: usize,
    pub h: usize,
    pub range: [f64; 2],
    pub near: f64,
    pub focus: f64,
    pub ortho: bool,
}

impl View {
    pub(crate) fn space(self, p: V) -> V {
        let d = p - self.eye;
        V(d.dot(self.right), d.dot(self.up), -d.dot(self.back))
    }

    pub(crate) fn project(self, v: V) -> V {
        if self.ortho {
            return V(
                self.w as f64 * 0.5 + v.0 * self.focal,
                self.h as f64 * 0.5 - v.1 * self.focal,
                v.2,
            );
        }
        V(
            self.w as f64 * 0.5 + v.0 * self.focal / v.2,
            self.h as f64 * 0.5 - v.1 * self.focal / v.2,
            1. / v.2,
        )
    }

    pub(crate) fn px_world(self, p: V) -> f64 {
        if self.ortho {
            1.0 / self.focal.max(1e-6)
        } else {
            self.space(p).2.max(0.01) / self.focal.max(1e-6)
        }
    }

    pub(super) fn world_normal(self, n: V) -> V {
        self.right * n.0 + self.up * n.1 + self.back * n.2
    }

    pub(crate) fn key(self) -> V {
        self.lights.map_or_else(
            || self.world_normal(V(-0.5, 0.75, 0.45)).unit(),
            |l| l.dir[0],
        )
    }

    pub(crate) fn normal(self, n: V) -> V {
        V(n.dot(self.right), n.dot(self.up), n.dot(self.back))
    }

    pub(crate) fn shadow_region(self) -> [V; 8] {
        let far = (2. * self.focus).min(self.range[1]).max(NEAR);
        std::array::from_fn(|i| {
            let d = if i & 4 == 0 { NEAR } else { far };
            let scale = if self.ortho { 1. } else { d } / (2. * self.focal);
            let x = if i & 1 == 0 { -1. } else { 1. };
            let y = if i & 2 == 0 { -1. } else { 1. };
            self.eye - self.back * d
                + self.right * (x * self.w as f64 * scale)
                + self.up * (y * self.h as f64 * scale)
        })
    }

    pub(super) fn basis(self) -> M {
        M([self.right, self.up, self.back], V::default())
    }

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

fn perlin1d(x: f64, seed: u32) -> f64 {
    let grad = |ix: i64| -> f64 {
        let mut h =
            (ix as u32).wrapping_mul(0x9e3779b1) ^ seed.wrapping_mul(0x85ebca6b) ^ 0xc2b2ae35;
        h ^= h >> 16;
        h = h.wrapping_mul(0x7feb352d);
        h ^= h >> 15;
        ((h as f64 / u32::MAX as f64) * 2.0) - 1.0
    };
    let i0 = x.floor() as i64;
    let f = x - i0 as f64;
    let g0 = grad(i0) * f;
    let g1 = grad(i0 + 1) * (f - 1.0);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    ((g0 + (g1 - g0) * u) * 1.9).clamp(-1.0, 1.0)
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
    let pitch = u.1.clamp(-0.999999, 0.999999).asin();
    let yaw = u.0.atan2(u.2);
    (yaw.to_degrees(), pitch.to_degrees(), d)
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
        "extreme_closeup" => (subject.head, 0.22 * h_subj, 50.0, 0.0, 0.0),
        "closeup" => (
            subject.head.lerp(subject.chest, 0.25),
            0.38 * h_subj,
            50.0,
            8.0,
            2.0,
        ),
        "medium" => (
            subject.chest.lerp(subject.hips, 0.30),
            0.72 * h_subj,
            42.0,
            12.0,
            3.0,
        ),
        "full" => (subject.center, 1.24 * h_subj, 38.0, 15.0, 4.0),
        "wide" => (subject.center, 2.15 * h_subj, 32.0, 18.0, 6.0),
        "low_angle_hero" => (
            subject.chest.lerp(subject.hips, 0.45),
            1.32 * h_subj,
            34.0,
            20.0,
            -18.0,
        ),
        "over_shoulder" => {
            let side = if shoulder_side == "left" { -1.0 } else { 1.0 };
            let sp = subject.shoulder_pos.unwrap_or_else(|| {
                let r_s = V::Y.cross(subject.forward).unit();
                subject.chest + r_s * (side * 0.16 * h_subj)
            });
            let tgt = subject.secondary_target.unwrap_or(subject.head);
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
        other => return fail(&format!("unknown shot_size '{other}'")),
    };
    let d = (fh / (2.0 * (0.5 * fov.to_radians()).tan()) / aspect.min(1.0)).max(0.15);
    base_yaw += rel_yaw;
    Ok((target, d, fov, base_yaw, pitch))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate_camera(
    j: &J,
    frame: f64,
    fps: f64,
    subject: &SubjectFrame,
    follow: V,
    w: usize,
    h: usize,
) -> R<View> {
    let keys = j["camera_keys"].list()?;
    let cam = &j["camera"];
    let aspect = (w.max(1) as f64) / (h.max(1) as f64);
    let mut target = subject.center;
    let mut eye = subject.center
        + V(
            0.,
            0.,
            subject.radius * 3.5 * (h as f64 / w.max(1) as f64).max(1.),
        );
    let mut fov = j["fov_deg"].opt_f(38.)?;
    let mut up = V::Y;
    let mut screen_offset = [0.0_f64, 0.0_f64];
    let default_distance = (eye - subject.center).len();

    let cam_shoulder = cam["shoulder_side"].s().unwrap_or("right");
    let cam_rig = if let Ok(sz) = cam["shot_size"].s() {
        Some(shot_size_defaults(sz, subject, aspect, cam_shoulder)?)
    } else {
        None
    };
    if let Some((rt, rd, rfov, ryaw, rpitch)) = cam_rig {
        target = rt;
        fov = rfov;
        eye = target + dir_from_angles(ryaw.to_radians(), rpitch.to_radians()) * rd;
    }

    type KeyRig = Option<(V, f64, f64, f64, f64)>;
    let key_rig = |key: &J| -> R<KeyRig> {
        if let Ok(sz) = key["shot_size"].s() {
            let side = key["shoulder_side"].s().unwrap_or(cam_shoulder);
            Ok(Some(shot_size_defaults(sz, subject, aspect, side)?))
        } else {
            Ok(cam_rig)
        }
    };

    let point = |key: &J, base: V, rig: Option<(V, f64, f64, f64, f64)>| -> R<V> {
        Ok(if key["target"] != J::Null {
            key["target"].numbers::<3>()?.into()
        } else if let Some((rt, _, _, _, _)) = rig {
            rt
        } else {
            base
        })
    };

    let position_angles = |key: &J, rig: Option<(V, f64, f64, f64, f64)>| -> R<(f64, f64, f64)> {
        let (def_yaw, def_pitch, def_dist) = if let Some((_, rd, _, ryaw, rpitch)) = rig {
            (ryaw, rpitch, rd)
        } else {
            (
                cam["yaw_deg"].opt_f(0.)?,
                cam["pitch_deg"].opt_f(0.)?,
                cam["distance"].opt_f(default_distance)?,
            )
        };
        let yaw = key["yaw_deg"].opt_f(def_yaw)?;
        let pitch = key["pitch_deg"].opt_f(def_pitch)?;
        let distance = key["distance"].opt_f(def_dist)?;
        if distance <= 0. {
            return fail("camera distance must be positive");
        }
        Ok((yaw, pitch, distance))
    };

    let position = |key: &J, tgt: V, rig: Option<(V, f64, f64, f64, f64)>| -> R<V> {
        if key["pos"] != J::Null {
            return Ok(key["pos"].numbers::<3>()?.into());
        }
        let (yaw, pitch, distance) = position_angles(key, rig)?;
        Ok(tgt + dir_from_angles(yaw.to_radians(), pitch.to_radians()) * distance)
    };

    let mut projection = cam["projection"].s().unwrap_or("perspective");
    let mut scale = cam["ortho_scale"].opt_f(subject.radius * 2.5)?;
    if *cam != J::Null {
        target = point(cam, target, cam_rig)?;
        eye = position(cam, target, cam_rig)?;
        fov = cam["fov_deg"].opt_f(if let Some((_, _, rfov, _, _)) = cam_rig {
            rfov
        } else {
            fov
        })?;
        if cam["up"] != J::Null {
            up = cam["up"].numbers::<3>()?.into();
        }
        if cam["screen_offset"] != J::Null {
            screen_offset = cam["screen_offset"].numbers::<2>()?;
        }
    }

    if !keys.is_empty() {
        let next = keys.partition_point(|k| k["frame"].u().unwrap() as f64 <= frame);
        let a = &keys[next.saturating_sub(1)];
        let b = &keys[next.min(keys.len() - 1)];
        let (l, r) = (a["frame"].u()? as f64, b["frame"].u()? as f64);
        let u = if r > l {
            crate::timeline::ease(&a["curve"], ((frame - l) / (r - l)).clamp(0.0, 1.0))?
        } else {
            0.
        };
        let rig_a = key_rig(a)?;
        let rig_b = key_rig(b)?;
        let ta = point(a, target, rig_a)?;
        let tb = point(b, target, rig_b)?;
        target = ta.lerp(tb, u);

        let orbit_keys = a["orbit"] == J::Bool(true) && a["pos"] == J::Null && b["pos"] == J::Null;
        if orbit_keys {
            let (ya, pa, da) = position_angles(a, rig_a)?;
            let (yb, pb, db) = position_angles(b, rig_b)?;
            let yaw = (ya + (yb - ya) * u).to_radians();
            let pitch = (pa + (pb - pa) * u).to_radians();
            let dist = da + (db - da) * u;
            eye = target + dir_from_angles(yaw, pitch) * dist;
        } else {
            let key_eye = |key: &J, t: V, rig: Option<(V, f64, f64, f64, f64)>| -> R<V> {
                if ["pos", "yaw_deg", "pitch_deg", "distance", "shot_size"]
                    .iter()
                    .all(|k| key[*k] == J::Null)
                {
                    Ok(eye + (t - target))
                } else {
                    position(key, t, rig)
                }
            };
            eye = key_eye(a, ta, rig_a)?.lerp(key_eye(b, tb, rig_b)?, u);
        }

        let sa = a["ortho_scale"].opt_f(scale)?;
        let sb = b["ortho_scale"].opt_f(scale)?;
        if sa <= 0. || sb <= 0. {
            return fail("ortho_scale must be positive");
        }
        scale = sa + (sb - sa) * u;
        projection = a["projection"].s().unwrap_or(projection);
        let fa_def = rig_a.map_or(fov, |r| r.2);
        let fb_def = rig_b.map_or(fov, |r| r.2);
        let fa = a["fov_deg"].opt_f(fa_def)?;
        let fb = b["fov_deg"].opt_f(fb_def)?;
        fov = fa + (fb - fa) * u;

        let oa = if a["screen_offset"] != J::Null {
            a["screen_offset"].numbers::<2>()?
        } else {
            screen_offset
        };
        let ob = if b["screen_offset"] != J::Null {
            b["screen_offset"].numbers::<2>()?
        } else {
            screen_offset
        };
        screen_offset = [oa[0] + (ob[0] - oa[0]) * u, oa[1] + (ob[1] - oa[1]) * u];
    }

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
        if !(1.0..179.0).contains(&fov0) || !(1.0..179.0).contains(&fov1) {
            return fail("dolly_zoom FOV must be in 1..179 deg");
        }
        let d0 = (eye - target).len().max(0.05);
        let h_ref = d0 * (0.5 * fov0.to_radians()).tan();
        fov = fov0 + (fov1 - fov0) * u;
        let d_new = h_ref / (0.5 * fov.to_radians()).tan().max(1e-6);
        eye = target + (eye - target).unit() * d_new;
    }

    if scale <= 0. || !matches!(projection, "perspective" | "ortho") {
        return fail("invalid camera projection or ortho_scale");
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
        let t_s = frame / fps.max(1.0);
        let nx = perlin1d(t_s * freq, seed.wrapping_add(1));
        let ny = perlin1d(t_s * freq * 0.87 + 3.1, seed.wrapping_add(2));
        let nz = perlin1d(t_s * freq * 0.65 + 7.7, seed.wrapping_add(3));
        let r_ang = perlin1d(t_s * freq * 0.73 + 11.3, seed.wrapping_add(4)) * rot_deg.to_radians();

        let b0 = (eye - target).unit();
        let r0 = up.cross(b0).unit();
        if r0.len() >= 0.99 {
            let u0 = b0.cross(r0);
            let delta = r0 * (nx * amp) + u0 * (ny * amp) + b0 * (nz * amp * 0.5);
            eye = eye + delta;
            target = target + delta * 0.35;
            let (s_r, c_r) = r_ang.sin_cos();
            up = (u0 * c_r + r0 * s_r).unit();
        }
    }

    let shake = &j["shake"];
    if *shake != J::Null {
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
    if right.len() < 0.99 || !(1.0..179.0).contains(&fov) {
        return fail("degenerate camera or invalid vertical FOV");
    }
    let near = cam["near_clip"].opt_f(NEAR)?;
    if !(0.0001..=10.0).contains(&near) {
        return fail("camera.near_clip must be in 0.0001..=10.0");
    }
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
        ortho: projection == "ortho",
        near,
        range: [
            (distance - subject.radius * 1.5).max(near),
            distance + subject.radius * 1.5,
        ],
    })
}

pub(super) fn camera(
    j: &J,
    frame: f64,
    center: V,
    radius: f64,
    follow: V,
    w: usize,
    h: usize,
) -> R<View> {
    let subject = SubjectFrame::from_bounds(center, radius);
    evaluate_camera(j, frame, 30.0, &subject, follow, w, h)
}

pub(super) fn look_at(
    eye: V,
    target: V,
    up: V,
    fov: f64,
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
    if right.len() < 0.99 || !(1.0..179.0).contains(&fov) {
        return fail("degenerate chase camera or invalid vertical FOV");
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
        ortho: false,
        near: NEAR,
        range: [(distance - radius * 1.5).max(NEAR), distance + radius * 1.5],
    })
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
        let show_gizmo = !active
            && (show_val == &J::Bool(true) || show_obj.is_some());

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
            return fail("first_person fov_deg must be in 1..179");
        }
        let near_clip = cam["near_clip"].opt_f(if active { 0.04 } else { NEAR })?;
        if !(0.0001..=10.0).contains(&near_clip) {
            return fail("camera.near_clip must be in 0.0001..=10.0");
        }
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
    let rig = crate::rig::HumanoidRigMap::resolve_humanoid(m);
    if let Some(&eye) = rig.eyes.first() {
        return Ok((eye, true));
    }
    if let Some(head) = rig.head {
        return Ok((head, false));
    }
    if let Some(neck) = rig.neck {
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
    let near = cfg.near_clip.max(NEAR);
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
        ortho: false,
        near,
        range: [near, far],
    })
}

pub(crate) fn compute_fp_cull_masks(
    m: &Model,
    attach_bone: usize,
    cull_self_head: bool,
    hide_meshes: &[String],
) -> (Vec<bool>, Vec<Option<Vec<[usize; 3]>>>) {
    let n_meshes = m.meshes.len();
    let mut hide_submesh = vec![false; n_meshes];
    let mut filtered_tris = vec![None; n_meshes];
    if !cull_self_head && hide_meshes.is_empty() {
        return (hide_submesh, filtered_tris);
    }
    let rig = crate::rig::HumanoidRigMap::resolve_humanoid(m);
    let mut head_bones = std::collections::BTreeSet::new();
    if cull_self_head {
        head_bones.insert(attach_bone);
        if let Some(h) = rig.head {
            head_bones.insert(h);
        }
        if let Some(nk) = rig.neck {
            head_bones.insert(nk);
        }
        for &e in &rig.eyes {
            head_bones.insert(e);
        }
        for (idx, name) in m.names.iter().enumerate() {
            let low = crate::rig::strip_rig_prefix(name).to_ascii_lowercase();
            if ["head", "skull", "face", "eye", "hair", "helmet", "mask", "hat", "visor", "hood", "jaw", "brow", "lash", "teeth", "beard"]
                .iter()
                .any(|kw| low.contains(kw))
            {
                head_bones.insert(idx);
            }
        }
        // Include all descendants of attach_bone and rig.head
        let roots: Vec<usize> = std::iter::once(attach_bone)
            .chain(rig.head)
            .collect();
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
                    .any(|kw| node_name.contains(kw) || mesh_name.contains(kw) || mat_name.contains(kw))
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
                img.put((px.0.round() as i32) + dx, (px.1.round() as i32) + dy, eye_col);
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
            let v = evaluate_camera(&j, f as f64, 30.0, &subject, V::default(), 320, 180)?;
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
                "orbit_arc": {"yaw_start_deg": -60, "yaw_end_deg": 120, "pitch_deg": 10, "distance": 4.0, "start_frame": 0, "end_frame": 30},
                "screen_offset": [0.33, -0.15]
              }
            }"#,
        )?;
        let subject = SubjectFrame::from_bounds(V(0., 1., 0.), 1.0);
        for f in [0, 10, 20, 30] {
            let v = evaluate_camera(&j, f as f64, 30.0, &subject, V::default(), 320, 240)?;
            let d = (v.eye - V(0., 1., 0.)).len();
            assert!((d - 4.0).abs() < 1e-9, "orbit_arc distance varied: {d}");
            let p_cam = v.space(V(0., 1., 0.));
            let px = v.project(p_cam);
            let ndc_x = 2.0 * px.0 / 320.0 - 1.0;
            let ndc_y = 1.0 - 2.0 * px.1 / 240.0;
            assert!(
                (ndc_x - 0.33).abs() < 0.02,
                "screen_offset x mismatch: {ndc_x}"
            );
            assert!(
                (ndc_y + 0.15).abs() < 0.02,
                "screen_offset y mismatch: {ndc_y}"
            );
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
        let v0 = evaluate_camera(&j, 0.0, 30.0, &subject, V::default(), 320, 240)?;
        let v1 = evaluate_camera(&j, 15.0, 30.0, &subject, V::default(), 320, 240)?;
        let v1_repeat = evaluate_camera(&j, 15.0, 30.0, &subject, V::default(), 320, 240)?;
        assert_eq!(v1.eye.a(), v1_repeat.eye.a());
        assert!(
            (v0.eye - v1.eye).len() > 1e-4,
            "handheld_drift should smoothly move eye over time"
        );

        let row = v1.track(15, 0.5, true);
        let q = Q::from(row["rot_quat"].numbers::<4>()?);
        assert!((q.rot(V(0., 0., 1.)) - track_vec(-v1.back, true)).len() < 1e-10);
        assert!((q.rot(V::Y) - track_vec(v1.up, true)).len() < 1e-10);
        Ok(())
    }
}
