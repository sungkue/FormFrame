use crate::{
    R,
    dynamics::{BodyPass, arc::analyze_trajectory, body_passes},
    fail,
    json::*,
    math::{M, Q, Tr, V},
    physics::DT,
};
use std::{collections::BTreeSet, f64::consts::TAU};

#[derive(Clone, Debug)]
pub struct Trajectory6Dof {
    /// Actor/clip time at which the solve starts (`t0`); `samples` times count from it.
    pub t0: f64,
    pub duration_s: f64,
    pub samples: Vec<(f64, Tr)>,
    // Intermediate RK4 orientations where one arc would miss a turn or a change of rate.
    turns: Vec<(f64, Q)>,
    pub bounds_min: V,
    pub bounds_max: V,
    pub report: J,
    /// Closest pass to each gravity body (`report.bodies`); no surface stops the solve there.
    pub(crate) bodies: Vec<BodyPass>,
}

impl Trajectory6Dof {
    /// Result warnings: one per gravity body the track goes below the surface of.
    pub(crate) fn warnings(&self, what: &str) -> Vec<String> {
        let passes = self.bodies.iter().enumerate();
        passes
            .filter_map(|(i, p)| p.warning(what, i, self.t0))
            .collect()
    }
    /// Solved transform at actor/clip time `t`: the initial state before `t0`, the final one after the solve.
    pub fn sample(&self, t: f64) -> Tr {
        if self.samples.is_empty() {
            return Tr::default();
        }
        let tc = (t - self.t0).clamp(0.0, self.duration_s.max(0.0));
        let i = self.samples.partition_point(|(st, _)| *st <= tc);
        if i == 0 {
            return self.samples[0].1;
        }
        if i >= self.samples.len() {
            return self.samples[self.samples.len() - 1].1;
        }
        let (t0, a) = self.samples[i - 1];
        let (t1, b) = self.samples[i];
        let span = (t1 - t0).max(1e-12);
        let u = ((tc - t0) / span).clamp(0.0, 1.0);
        let q = if self.turns.is_empty() {
            a.q.slerp(b.q, u)
        } else {
            let (left, right) = self
                .turns
                .split_at(self.turns.partition_point(|(t, _)| *t <= tc));
            let (ta, qa) = left
                .last()
                .copied()
                .filter(|(t, _)| *t > t0)
                .unwrap_or((t0, a.q));
            let (tb, qb) = right
                .first()
                .copied()
                .filter(|(t, _)| *t < t1)
                .unwrap_or((t1, b.q));
            qa.slerp(qb, (tc - ta) / (tb - ta))
        };
        Tr {
            t: a.t.lerp(b.t, u),
            q,
            s: a.s.lerp(b.s, u),
        }
    }

    pub fn sample_frames(&self, fps: f64, frames: usize) -> Vec<Tr> {
        let mut out = Vec::with_capacity(frames);
        let mut prev_q: Option<Q> = None;
        let denom = fps.max(1.0);
        for f in 0..frames {
            let mut tr = self.sample(f as f64 / denom);
            if let Some(pq) = prev_q
                && tr.q.dot(pq) < 0.0
            {
                tr.q = Q(-tr.q.0, -tr.q.1);
            }
            prev_q = Some(tr.q);
            out.push(tr);
        }
        out
    }
}

#[derive(Clone, Copy, Debug)]
struct State6 {
    pos: V,
    vel: V,
    q: Q,
    omega: V,
    mass: f64,
}

impl State6 {
    fn step_combine(a: Self, k: Deriv6, h: f64) -> Self {
        Self {
            pos: a.pos + k.dpos * h,
            vel: a.vel + k.dvel * h,
            q: Q(a.q.0 + k.dq.0 * h, a.q.1 + k.dq.1 * h).unit(),
            omega: a.omega + k.domega * h,
            mass: (a.mass + k.dmass * h).max(1e-3),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Deriv6 {
    dpos: V,
    dvel: V,
    dq: Q,
    domega: V,
    dmass: f64,
}

#[derive(Clone, Debug)]
struct GravityBody {
    pos: V,
    mu: f64,
    radius: f64,
    atmo_height: f64,
    rho0: f64,
    scale_height: f64,
}

#[derive(Clone, Debug)]
struct AeroParams {
    enabled: bool,
    wing_area: f64,
    cl0: f64,
    cl_alpha: f64,
    cd0: f64,
    k_ind: f64,
    cy_beta: f64,
    stall_rad: f64,
    cm_alpha: f64,
    cn_beta: f64,
    damp_rate: V,
    rho0: f64,
    scale_height: f64,
    wind: V,
}

#[derive(Clone, Debug)]
struct GroundParams {
    y: Option<f64>,
    gear_height: f64,
    k_gear: f64,
    c_gear: f64,
    mu_roll: f64,
    mu_brake: f64,
    mu_lat: f64,
}

/// Where the attitude PD aims the body ([`attitude_target`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AttitudeMode {
    /// No control torque.
    Free,
    /// Damps the body rates and keeps the attitude it settles at.
    Hold,
    Prograde,
    Retrograde,
    /// Nose `alpha_deg` above the velocity, toward up.
    VelocityAlpha,
    /// Nose `alpha_deg` above the reversed velocity: velocity_alpha flown tail first (reentry `retrograde`).
    RetroAlpha,
    /// Nose away from `gravity_bodies[0]` (+Y without one).
    Radial,
    /// Nose along radial x velocity, the orbit normal.
    Normal,
    Horizon,
    TargetDir,
}

/// Speed (m/s) below which the velocity gives no aim: under 1 cm/s a body moves less than 0.5 mm per
/// 24 fps frame, so its heading is invisible; the velocity modes then hold the attitude.
const MIN_AIM_SPEED: f64 = 0.01;
/// Look-ahead (s) along the current motion that measures how fast the aim itself turns.
const AIM_RATE_DT: f64 = 1e-6;

#[derive(Clone, Debug)]
struct CommandKey {
    t: f64,
    throttle: f64,
    brake: f64,
    force_local: V,
    force_world: V,
    torque_local: V,
    attitude_mode: AttitudeMode,
    pitch_deg: f64,
    bank_deg: f64,
    yaw_deg: f64,
    alpha_deg: f64,
    target_dir: V,
    on_ground_align: bool,
}

impl CommandKey {
    /// `prev` with the command fields `j` names replaced; omitted fields keep `prev`'s value.
    /// `at` is the request path prefix of `j` for errors ("" or "commands[i].").
    fn patched(j: &J, prev: &Self, at: &str) -> R<Self> {
        // brake is a fraction of full braking: past 1 the spoiler lift factor 1 - 0.85 brake flips
        // sign, below 0 the friction and drag terms push the body forward.
        let brake = j["brake"].opt_f(prev.brake)?;
        if !(0.0..=1.0).contains(&brake) {
            return fail(&format!(
                "6dof {at}brake must be within 0..=1 (fraction of full braking), got {brake}"
            ));
        }
        Ok(Self {
            t: prev.t,
            throttle: j["throttle"].opt_f(prev.throttle)?,
            brake,
            force_local: opt_v3(j, "force_local", prev.force_local)?,
            force_world: opt_v3(j, "force_world", prev.force_world)?,
            torque_local: opt_v3(j, "torque_local", prev.torque_local)?,
            attitude_mode: parse_attitude_mode(&j["attitude_mode"], prev.attitude_mode)?,
            pitch_deg: j["pitch_deg"].opt_f(prev.pitch_deg)?,
            bank_deg: j["bank_deg"].opt_f(prev.bank_deg)?,
            yaw_deg: j["yaw_deg"].opt_f(prev.yaw_deg)?,
            alpha_deg: j["alpha_deg"].opt_f(prev.alpha_deg)?,
            target_dir: opt_v3(j, "target_dir", prev.target_dir)?,
            on_ground_align: opt_flag(j, "on_ground_align", prev.on_ground_align)?,
        })
    }
}

/// Body nose / thrust axis named by `forward_axis` (shared by `motion_6dof` and `flight_6dof`).
pub(crate) fn forward_axis(name: &str) -> R<V> {
    match name {
        "-z" => Ok(V(0.0, 0.0, -1.0)),
        "+z" | "z" => Ok(V(0.0, 0.0, 1.0)),
        "+x" | "x" => Ok(V(1.0, 0.0, 0.0)),
        "-x" => Ok(V(-1.0, 0.0, 0.0)),
        "+y" | "y" => Ok(V(0.0, 1.0, 0.0)),
        "-y" => Ok(V(0.0, -1.0, 0.0)),
        _ => fail("forward_axis must be one of -z, +z, +x, -x, +y, -y"),
    }
}

/// Top-level fields only some kinds read; any other kind rejects them instead of ignoring them.
const KIND_ONLY_FIELDS: &[(&str, &[&str])] = &[
    ("attitude_mode", &["free_6dof", "orbital"]),
    ("target_dir", &["free_6dof", "orbital"]),
    ("alpha_deg", &["free_6dof", "orbital", "reentry"]),
    (
        "bank_deg",
        &["free_6dof", "orbital", "runway_takeoff", "reentry"],
    ),
    ("body_pos", &["orbital"]),
    ("body_radius", &["orbital"]),
    ("orbit_radius", &["orbital"]),
    ("orbit_period_s", &["orbital"]),
    ("mu", &["orbital"]),
    ("eccentricity", &["orbital"]),
    ("inclination_deg", &["orbital"]),
    ("start_angle_deg", &["orbital"]),
    ("retrograde", &["orbital", "reentry"]),
    ("vr_m_s", &["runway_takeoff"]),
    ("climb_alpha_deg", &["runway_takeoff"]),
    ("glideslope_deg", &["glideslope_landing"]),
    ("approach_speed_m_s", &["glideslope_landing"]),
    ("flare_height_m", &["glideslope_landing"]),
    ("touchdown_pos", &["glideslope_landing"]),
    ("approach_alpha_deg", &["glideslope_landing"]),
    ("flare_alpha_deg", &["glideslope_landing"]),
    ("entry_speed_m_s", &["reentry"]),
    ("entry_angle_deg", &["reentry"]),
];

#[derive(Debug)]
struct BodyAxes {
    right: V,
    up: V,
    fwd: V,
    base_rot_t: M,
}

impl BodyAxes {
    fn from_forward_name(name: &str) -> R<Self> {
        let fwd = forward_axis(name)?;
        let hint = if fwd.1.abs() < 0.9 {
            V::Y
        } else {
            V(0.0, 0.0, 1.0)
        };
        let right = fwd.cross(hint).unit();
        let up = right.cross(fwd).unit();
        let back = -fwd;
        // Columns of R_body are [right, up, back]; its transpose maps world->body canonical basis.
        let base_rot_t = M(
            [
                V(right.0, up.0, back.0),
                V(right.1, up.1, back.1),
                V(right.2, up.2, back.2),
            ],
            V::default(),
        );
        Ok(Self {
            right,
            up,
            fwd,
            base_rot_t,
        })
    }

    /// Horizontal heading `yaw_deg`: forward_axis flattened onto the horizontal (-Z for a +-Y nose)
    /// turned about +Y like rot_deg's Y, so yaw 0 keeps the authored heading. A target, never a rate.
    fn heading(&self, yaw_deg: f64) -> V {
        let flat = V(self.fwd.0, 0.0, self.fwd.2);
        let h = if flat.len() > 0.5 {
            flat.unit()
        } else {
            V(0.0, 0.0, -1.0)
        };
        let (s, c) = yaw_deg.to_radians().sin_cos();
        V(h.0 * c + h.2 * s, 0.0, h.2 * c - h.0 * s)
    }

    fn quat_from_world_dir(&self, fwd_world: V, up_hint: V, bank_rad: f64) -> Q {
        let f = fwd_world.unit();
        let raw_cross = f.cross(up_hint);
        let r0 = if raw_cross.len() > 1e-6 {
            raw_cross.unit()
        } else {
            f.perp()
        };
        let u0 = r0.cross(f).unit();
        let (sb, cb) = bank_rad.sin_cos();
        let rw = r0 * cb - u0 * sb;
        let uw = r0 * sb + u0 * cb;
        let bw = -f;
        let m_world = M([rw, uw, bw], V::default());
        m_world.mul(self.base_rot_t).decomp().q.unit()
    }
}

#[derive(Debug)]
struct SolverConfig {
    duration_s: f64,
    dry_mass: f64,
    burn_rate: f64,
    inertia: V,
    max_thrust_n: f64,
    kp_att: V,
    kd_att: V,
    max_torque: V,
    uniform_gravity: V,
    bodies: Vec<GravityBody>,
    aero: AeroParams,
    ground: GroundParams,
    axes: BodyAxes,
    commands: Vec<CommandKey>,
    initial: State6,
}

fn opt_flag(j: &J, k: &str, default: bool) -> R<bool> {
    if j[k] == J::Null {
        Ok(default)
    } else {
        j[k].flag()
    }
}

fn opt_v3(j: &J, k: &str, default: V) -> R<V> {
    if j[k] == J::Null {
        Ok(default)
    } else {
        Ok(V::from(j[k].numbers::<3>()?))
    }
}

fn parse_attitude_mode(j: &J, default: AttitudeMode) -> R<AttitudeMode> {
    if j == &J::Null {
        return Ok(default);
    }
    match j.s()? {
        "free" => Ok(AttitudeMode::Free),
        "hold" => Ok(AttitudeMode::Hold),
        "prograde" => Ok(AttitudeMode::Prograde),
        "retrograde" => Ok(AttitudeMode::Retrograde),
        "velocity_alpha" => Ok(AttitudeMode::VelocityAlpha),
        "radial" => Ok(AttitudeMode::Radial),
        "normal" => Ok(AttitudeMode::Normal),
        "horizon" => Ok(AttitudeMode::Horizon),
        "target_dir" => Ok(AttitudeMode::TargetDir),
        other => fail(&format!("unknown 6dof attitude_mode '{other}'")),
    }
}

fn build_config(j: &J, fallback_duration_s: f64) -> R<SolverConfig> {
    let kind = j["kind"].s().unwrap_or("free_6dof");
    if let Some((field, kinds)) = KIND_ONLY_FIELDS
        .iter()
        .find(|(f, kinds)| j[*f] != J::Null && !kinds.contains(&kind))
    {
        return fail(&format!(
            "6dof kind '{kind}' ignores field '{field}' (read only by {})",
            kinds.join(", ")
        ));
    }
    let user_commands = j["commands"].list()?;
    if !user_commands.is_empty() && !matches!(kind, "free_6dof" | "orbital") {
        return fail(&format!(
            "6dof kind '{kind}' runs its built-in command program and does not take commands; omit commands, or script every key with kind 'free_6dof' (set gravity, aero and ground_y yourself)"
        ));
    }
    let duration_s = j["duration_s"].opt_f(fallback_duration_s)?;
    if !duration_s.is_finite() || duration_s <= 0.0 {
        return fail("6dof duration_s must be a finite number > 0");
    }
    super::check_track_size(
        "6dof",
        (duration_s / DT).ceil() + 1.0,
        std::mem::size_of::<(f64, Tr)>(),
        "shorten duration_s",
    )?;
    let axes = BodyAxes::from_forward_name(j["forward_axis"].s().unwrap_or("-z"))?;

    let mass = j["mass"].opt_f(10_000.0)?;
    if !mass.is_finite() || mass <= 0.0 {
        return fail("6dof mass must be positive");
    }
    let dry_mass = j["dry_mass"].opt_f(mass * 0.65)?;
    let burn_rate = j["burn_rate"].opt_f(0.0)?;
    if dry_mass <= 0.0 || dry_mass > mass || burn_rate < 0.0 {
        return fail("invalid 6dof dry_mass or burn_rate");
    }
    let inertia = opt_v3(j, "inertia", V(mass * 18.0, mass * 42.0, mass * 32.0))?;
    if inertia.0 <= 0.0 || inertia.1 <= 0.0 || inertia.2 <= 0.0 {
        return fail("6dof inertia components must be positive");
    }

    if j["twr"] != J::Null && j["max_thrust_n"] != J::Null {
        return fail(
            "6dof ignores twr when max_thrust_n is given; give one (max_thrust_n = twr * mass * 9.80665)",
        );
    }
    let twr = j["twr"].opt_f(1.35)?;
    let max_thrust_n = j["max_thrust_n"].opt_f(mass * 9.80665 * twr)?;
    let kp_att = opt_v3(
        j,
        "kp_att",
        V(inertia.0 * 14.0, inertia.1 * 12.0, inertia.2 * 14.0),
    )?;
    let kd_att = opt_v3(
        j,
        "kd_att",
        V(inertia.0 * 7.0, inertia.1 * 6.5, inertia.2 * 7.0),
    )?;
    let max_torque = opt_v3(
        j,
        "max_torque",
        V(inertia.0 * 18.0, inertia.1 * 18.0, inertia.2 * 18.0),
    )?;

    let mut uniform_gravity = if j["gravity"] != J::Null {
        V::from(j["gravity"].numbers::<3>()?)
    } else if matches!(kind, "runway_takeoff" | "glideslope_landing") {
        V(0.0, -9.80665, 0.0)
    } else {
        V::default()
    };

    let mut bodies = Vec::new();
    for b in j["gravity_bodies"].list()? {
        let pos = opt_v3(b, "pos", V::default())?;
        let radius = b["radius"].opt_f(10.0)?;
        let mu = b["mu"].opt_f(0.0)?;
        if mu < 0.0 || radius <= 0.0 {
            return fail("gravity_body requires radius > 0 and mu >= 0");
        }
        bodies.push(GravityBody {
            pos,
            mu,
            radius,
            atmo_height: b["atmo_height"].opt_f(0.0)?,
            rho0: b["rho0"].opt_f(0.0)?,
            scale_height: b["scale_height"].opt_f(500.0)?,
        });
    }

    let aero_j = &j["aero"];
    let aero_default_on = matches!(kind, "runway_takeoff" | "glideslope_landing" | "reentry");
    let aero_enabled = if *aero_j == J::Null {
        aero_default_on
    } else {
        opt_flag(aero_j, "enabled", true)?
    };
    let aero = AeroParams {
        enabled: aero_enabled,
        wing_area: aero_j["wing_area"].opt_f(68.0)?,
        cl0: aero_j["cl0"].opt_f(0.18)?,
        cl_alpha: aero_j["cl_alpha"].opt_f(4.6)?,
        cd0: aero_j["cd0"].opt_f(if kind == "reentry" { 0.42 } else { 0.032 })?,
        k_ind: aero_j["k_ind"].opt_f(0.055)?,
        cy_beta: aero_j["cy_beta"].opt_f(1.2)?,
        stall_rad: aero_j["stall_deg"].opt_f(42.0)?.to_radians(),
        cm_alpha: aero_j["cm_alpha"].opt_f(0.0)?,
        cn_beta: aero_j["cn_beta"].opt_f(0.0)?,
        damp_rate: opt_v3(
            aero_j,
            "damp_rate",
            V(inertia.0 * 0.6, inertia.1 * 0.6, inertia.2 * 0.6),
        )?,
        rho0: aero_j["rho0"].opt_f(1.225)?,
        scale_height: aero_j["scale_height"].opt_f(8500.0)?,
        wind: opt_v3(aero_j, "wind", V::default())?,
    };

    let ground_y = if j["ground_y"] != J::Null {
        Some(j["ground_y"].f()?)
    } else if matches!(kind, "runway_takeoff" | "glideslope_landing") {
        Some(0.0)
    } else {
        None
    };
    let omega_gear = 16.0;
    let ground = GroundParams {
        y: ground_y,
        gear_height: j["gear_height"].opt_f(0.0)?,
        k_gear: j["k_gear"].opt_f(mass * omega_gear * omega_gear)?,
        c_gear: j["c_gear"].opt_f(2.0 * 0.90 * mass * omega_gear)?,
        mu_roll: j["mu_roll"].opt_f(0.025)?,
        mu_brake: j["mu_brake"].opt_f(0.95)?,
        mu_lat: j["mu_lat"].opt_f(1.8)?,
    };

    let mut initial = State6 {
        pos: opt_v3(j, "pos", V::default())?,
        vel: opt_v3(j, "vel", V::default())?,
        q: Q::from_euler_zyx_deg(opt_v3(j, "rot_deg", V::default())?),
        omega: opt_v3(j, "omega_deg_s", V::default())? * (std::f64::consts::PI / 180.0),
        mass,
    };

    // free_6dof / orbital: the top-level attitude fields are the key before the first command,
    // and every command keeps the fields it omits from the key before it.
    let mut prev = CommandKey::patched(
        j,
        &CommandKey {
            t: 0.0,
            throttle: 0.0,
            brake: 0.0,
            force_local: V::default(),
            force_world: V::default(),
            torque_local: V::default(),
            attitude_mode: if kind == "orbital" {
                AttitudeMode::Prograde
            } else {
                AttitudeMode::Free
            },
            pitch_deg: 0.0,
            bank_deg: 0.0,
            yaw_deg: 0.0,
            alpha_deg: 0.0,
            target_dir: V(0.0, 0.0, -1.0),
            on_ground_align: false,
        },
        "",
    )?;
    let mut commands = Vec::with_capacity(user_commands.len().max(1));
    for (i, ck) in user_commands.iter().enumerate() {
        let t = ck["t"].f()?;
        if !t.is_finite() || t < prev.t {
            return fail("6dof commands t must be finite, >= 0 and non-decreasing");
        }
        prev = CommandKey {
            t,
            ..CommandKey::patched(ck, &prev, &format!("commands[{i}]."))?
        };
        commands.push(prev.clone());
    }
    if commands.is_empty() {
        commands.push(prev);
    }

    match kind {
        "free_6dof" => {}
        "orbital" => {
            // gravity_bodies[0] is the central body; otherwise mu wins over orbit_period_s.
            let ignored: &[&str] = if !bodies.is_empty() {
                &["body_pos", "body_radius", "mu", "orbit_period_s"]
            } else if j["mu"] != J::Null {
                &["orbit_period_s"]
            } else {
                &[]
            };
            if let Some(f) = ignored.iter().find(|f| j[**f] != J::Null) {
                let by = if bodies.is_empty() {
                    "mu"
                } else {
                    "gravity_bodies"
                };
                return fail(&format!("6dof orbital ignores {f} when {by} is given"));
            }
            uniform_gravity = if j["gravity"] != J::Null {
                V::from(j["gravity"].numbers::<3>()?)
            } else {
                V::default()
            };
            let body_pos = opt_v3(j, "body_pos", V::default())?;
            let radius = j["body_radius"].opt_f(36.0)?;
            let orbit_r = j["orbit_radius"].opt_f(47.0)?;
            let ecc = j["eccentricity"].opt_f(0.0)?;
            // mu from a period needs a closed orbit: semi-major axis orbit_radius / (1 - e)
            let mu_from_period = bodies.is_empty() && j["mu"] == J::Null;
            if ecc < 0.0 || mu_from_period && ecc >= 1.0 {
                let closed = if mu_from_period {
                    " and < 1 when mu comes from orbit_period_s or duration_s (an open orbit needs mu or gravity_bodies)"
                } else {
                    ""
                };
                return fail(&format!(
                    "6dof orbital eccentricity must be >= 0{closed}, got {ecc}"
                ));
            }
            let inc = j["inclination_deg"].opt_f(0.0)?.to_radians();
            let start_ang = j["start_angle_deg"].opt_f(0.0)?.to_radians();
            let retro = opt_flag(j, "retrograde", false)?;
            let mu = if let Some(b0) = bodies.first() {
                b0.mu
            } else if j["mu"] != J::Null {
                j["mu"].f()?
            } else {
                let period = j["orbit_period_s"].opt_f(duration_s)?;
                (TAU / period).powi(2) * (orbit_r / (1.0 - ecc)).powi(3)
            };
            if bodies.is_empty() {
                bodies.push(GravityBody {
                    pos: body_pos,
                    mu,
                    radius,
                    atmo_height: 0.0,
                    rho0: 0.0,
                    scale_height: 500.0,
                });
            }
            if j["pos"] == J::Null && j["vel"] == J::Null {
                let r_rel = V(
                    orbit_r * start_ang.cos(),
                    orbit_r * start_ang.sin() * inc.sin(),
                    orbit_r * start_ang.sin() * inc.cos(),
                );
                let tangent = V(
                    -start_ang.sin(),
                    start_ang.cos() * inc.sin(),
                    start_ang.cos() * inc.cos(),
                )
                .unit()
                    * if retro { -1.0 } else { 1.0 };
                let speed = (mu * (1.0 + ecc) / orbit_r).sqrt();
                initial.pos = bodies[0].pos + r_rel;
                initial.vel = tangent * speed;
            }
        }
        "runway_takeoff" => {
            let gy = ground.y.unwrap_or(0.0);
            let yaw_deg = j["yaw_deg"].opt_f(0.0)?;
            let fwd_dir = axes.heading(yaw_deg);
            if j["pos"] == J::Null {
                initial.pos = V(0.0, gy + ground.gear_height, 0.0);
            }
            let vr = j["vr_m_s"].opt_f(38.0)?;
            let climb_alpha = j["climb_alpha_deg"].opt_f(14.0)?;
            let bank_deg = j["bank_deg"].opt_f(0.0)?;
            // Spool up over 0..1.5s, accelerate to V_R = max(0.35 * duration), rotate & climb!
            let t_spool = (duration_s * 0.14).min(1.6);
            let accel_est = (max_thrust_n / mass - ground.mu_roll * 9.80665).max(3.0);
            let latest = duration_s * 0.65;
            let t_rot = (vr / accel_est + t_spool * 0.5).clamp((t_spool + 0.5).min(latest), latest);
            commands = vec![
                CommandKey {
                    t: 0.0,
                    throttle: 0.25,
                    brake: 0.0,
                    force_local: V::default(),
                    force_world: V::default(),
                    torque_local: V::default(),
                    attitude_mode: AttitudeMode::Horizon,
                    pitch_deg: 0.0,
                    bank_deg: 0.0,
                    yaw_deg,
                    alpha_deg: 0.0,
                    target_dir: fwd_dir,
                    on_ground_align: true,
                },
                CommandKey {
                    t: t_spool,
                    throttle: 1.0,
                    brake: 0.0,
                    force_local: V::default(),
                    force_world: V::default(),
                    torque_local: V::default(),
                    attitude_mode: AttitudeMode::Horizon,
                    pitch_deg: 0.0,
                    bank_deg: 0.0,
                    yaw_deg,
                    alpha_deg: 0.0,
                    target_dir: fwd_dir,
                    on_ground_align: true,
                },
                CommandKey {
                    t: t_rot,
                    throttle: 1.0,
                    brake: 0.0,
                    force_local: V::default(),
                    force_world: V::default(),
                    torque_local: V::default(),
                    attitude_mode: AttitudeMode::Horizon,
                    pitch_deg: 1.5,
                    bank_deg: 0.0,
                    yaw_deg,
                    alpha_deg: 0.0,
                    target_dir: fwd_dir,
                    on_ground_align: true,
                },
                CommandKey {
                    t: (t_rot + 1.4).min(duration_s * 0.85),
                    throttle: 1.0,
                    brake: 0.0,
                    force_local: V::default(),
                    force_world: V::default(),
                    torque_local: V::default(),
                    attitude_mode: AttitudeMode::VelocityAlpha,
                    pitch_deg: climb_alpha,
                    bank_deg: bank_deg * 0.4,
                    yaw_deg,
                    alpha_deg: climb_alpha,
                    target_dir: fwd_dir,
                    on_ground_align: false,
                },
                CommandKey {
                    t: duration_s,
                    throttle: 1.0,
                    brake: 0.0,
                    force_local: V::default(),
                    force_world: V::default(),
                    torque_local: V::default(),
                    attitude_mode: AttitudeMode::VelocityAlpha,
                    pitch_deg: climb_alpha,
                    bank_deg,
                    yaw_deg,
                    alpha_deg: climb_alpha,
                    target_dir: fwd_dir,
                    on_ground_align: false,
                },
            ];
        }
        "glideslope_landing" => {
            let gy = ground.y.unwrap_or(0.0);
            let yaw_deg = j["yaw_deg"].opt_f(0.0)?;
            let fwd_horiz = axes.heading(yaw_deg);
            let glide_rad = j["glideslope_deg"].opt_f(6.0)?.to_radians();
            let speed0 = j["approach_speed_m_s"].opt_f(48.0)?;
            let flare_h = j["flare_height_m"].opt_f(8.5)?;
            let td_point = opt_v3(j, "touchdown_pos", V::default())?;
            let approach_t = duration_s * 0.42;
            let dist_init = speed0 * approach_t * 0.92;
            let vel_dir = (fwd_horiz * glide_rad.cos() - V::Y * glide_rad.sin()).unit();
            if j["pos"] == J::Null {
                initial.pos = td_point - fwd_horiz * (dist_init * glide_rad.cos())
                    + V::Y * (gy + ground.gear_height + dist_init * glide_rad.sin());
            }
            if j["vel"] == J::Null {
                initial.vel = vel_dir * speed0;
            }
            let init_alpha = j["approach_alpha_deg"].opt_f(4.5)?;
            let flare_alpha = j["flare_alpha_deg"].opt_f(11.5)?;
            // Compress the authored margins proportionally on very short shots.
            let t_flare = if approach_t < 0.7 {
                approach_t * (0.4 / 0.7)
            } else {
                (approach_t - flare_h / (speed0 * glide_rad.sin()).max(2.0))
                    .clamp(0.4, (approach_t - 0.3).max(0.4))
            };
            let rollout = ((duration_s - approach_t) / 1.1).min(1.0);
            commands = vec![
                CommandKey {
                    t: 0.0,
                    throttle: 0.14,
                    brake: 0.0,
                    force_local: V::default(),
                    force_world: V::default(),
                    torque_local: V::default(),
                    attitude_mode: AttitudeMode::VelocityAlpha,
                    pitch_deg: 0.0,
                    bank_deg: 0.0,
                    yaw_deg,
                    alpha_deg: init_alpha,
                    target_dir: fwd_horiz,
                    on_ground_align: false,
                },
                CommandKey {
                    t: t_flare,
                    throttle: 0.04,
                    brake: 0.0,
                    force_local: V::default(),
                    force_world: V::default(),
                    torque_local: V::default(),
                    attitude_mode: AttitudeMode::VelocityAlpha,
                    pitch_deg: 0.0,
                    bank_deg: 0.0,
                    yaw_deg,
                    alpha_deg: flare_alpha,
                    target_dir: fwd_horiz,
                    on_ground_align: false,
                },
                CommandKey {
                    t: approach_t + 0.3 * rollout,
                    throttle: -0.25,
                    brake: 0.75,
                    force_local: V::default(),
                    force_world: V::default(),
                    torque_local: V::default(),
                    attitude_mode: AttitudeMode::Horizon,
                    pitch_deg: 3.0,
                    bank_deg: 0.0,
                    yaw_deg,
                    alpha_deg: 3.0,
                    target_dir: fwd_horiz,
                    on_ground_align: true,
                },
                CommandKey {
                    t: (approach_t + 1.1).min(duration_s),
                    throttle: -0.30,
                    brake: 1.0,
                    force_local: V::default(),
                    force_world: V::default(),
                    torque_local: V::default(),
                    attitude_mode: AttitudeMode::Horizon,
                    pitch_deg: 0.0,
                    bank_deg: 0.0,
                    yaw_deg,
                    alpha_deg: 0.0,
                    target_dir: fwd_horiz,
                    on_ground_align: true,
                },
                CommandKey {
                    t: duration_s,
                    throttle: 0.0,
                    brake: 1.0,
                    force_local: V::default(),
                    force_world: V::default(),
                    torque_local: V::default(),
                    attitude_mode: AttitudeMode::Horizon,
                    pitch_deg: 0.0,
                    bank_deg: 0.0,
                    yaw_deg,
                    alpha_deg: 0.0,
                    target_dir: fwd_horiz,
                    on_ground_align: true,
                },
            ];
        }
        "reentry" => {
            if j["gravity"] == J::Null && bodies.is_empty() {
                uniform_gravity = V(0.0, -3.5, 0.0);
            }
            let speed0 = j["entry_speed_m_s"].opt_f(280.0)?;
            let angle_rad = j["entry_angle_deg"].opt_f(14.0)?.to_radians();
            let horiz = axes.heading(j["yaw_deg"].opt_f(-35.0)?);
            let vel_dir = (horiz * angle_rad.cos() - V::Y * angle_rad.sin()).unit();
            if j["pos"] == J::Null {
                initial.pos = V(-horiz.0 * 90.0, 22.0, -horiz.2 * 90.0);
            }
            if j["vel"] == J::Null {
                initial.vel = vel_dir * speed0;
            }
            let alpha_deg = j["alpha_deg"].opt_f(32.0)?;
            let bank_deg = j["bank_deg"].opt_f(16.0)?;
            // retrograde: heat shield first, the same program about the reversed velocity.
            let attitude_mode = if opt_flag(j, "retrograde", false)? {
                AttitudeMode::RetroAlpha
            } else {
                AttitudeMode::VelocityAlpha
            };
            commands = vec![
                CommandKey {
                    t: 0.0,
                    throttle: 0.0,
                    brake: 0.0,
                    force_local: V::default(),
                    force_world: V::default(),
                    torque_local: V::default(),
                    attitude_mode,
                    pitch_deg: 0.0,
                    bank_deg,
                    yaw_deg: 0.0,
                    alpha_deg,
                    target_dir: V(0.0, 0.0, -1.0),
                    on_ground_align: false,
                },
                CommandKey {
                    t: duration_s * 0.65,
                    throttle: 0.0,
                    brake: 0.0,
                    force_local: V::default(),
                    force_world: V::default(),
                    torque_local: V::default(),
                    attitude_mode,
                    pitch_deg: 0.0,
                    bank_deg: -bank_deg * 0.6,
                    yaw_deg: 0.0,
                    alpha_deg: alpha_deg * 0.78,
                    target_dir: V(0.0, 0.0, -1.0),
                    on_ground_align: false,
                },
                CommandKey {
                    t: duration_s,
                    throttle: 0.0,
                    brake: 0.0,
                    force_local: V::default(),
                    force_world: V::default(),
                    torque_local: V::default(),
                    attitude_mode,
                    pitch_deg: 0.0,
                    bank_deg: 0.0,
                    yaw_deg: 0.0,
                    alpha_deg: alpha_deg * 0.55,
                    target_dir: V(0.0, 0.0, -1.0),
                    on_ground_align: false,
                },
            ];
        }
        other => return fail(&format!("unknown 6dof kind '{other}'")),
    }

    let mut cfg = SolverConfig {
        duration_s,
        dry_mass,
        burn_rate,
        inertia,
        max_thrust_n,
        kp_att,
        kd_att,
        max_torque,
        uniform_gravity,
        bodies,
        aero,
        ground,
        axes,
        commands,
        initial,
    };
    // A preset kind starts at the attitude its first command aims at (orbital: prograde when that
    // key does not aim), so the solve opens without a turn; rot_deg overrides it.
    if kind != "free_6dof" && j["rot_deg"] == J::Null {
        let mut first = eval_command(&cfg.commands, 0.0);
        if matches!(first.attitude_mode, AttitudeMode::Free | AttitudeMode::Hold) {
            first.attitude_mode = AttitudeMode::Prograde;
        }
        let s = cfg.initial;
        let grounded = ground_pen(&cfg, s.pos).is_some();
        if let Some(q) = attitude_target(&cfg, &first, s.pos, s.vel, s.q, grounded) {
            cfg.initial.q = q;
        }
    }
    Ok(cfg)
}

/// Command at `t` from non-empty keys: numbers and vectors ease (smoothstep) between keys, target_dir
/// turning along the great circle; `attitude_mode` and `on_ground_align` switch at the next key's time.
fn eval_command(keys: &[CommandKey], t: f64) -> CommandKey {
    if t <= keys[0].t {
        return keys[0].clone();
    }
    if t >= keys[keys.len() - 1].t {
        return keys[keys.len() - 1].clone();
    }
    let idx = keys.partition_point(|k| k.t <= t).clamp(1, keys.len() - 1);
    let a = &keys[idx - 1];
    let b = &keys[idx];
    let span = (b.t - a.t).max(1e-9);
    let u = ((t - a.t) / span).clamp(0.0, 1.0);
    let s = u * u * (3.0 - 2.0 * u);
    let lerp_f = |x: f64, y: f64| x + (y - x) * s;
    CommandKey {
        t,
        throttle: lerp_f(a.throttle, b.throttle),
        brake: lerp_f(a.brake, b.brake),
        force_local: a.force_local.lerp(b.force_local, s),
        force_world: a.force_world.lerp(b.force_world, s),
        torque_local: a.torque_local.lerp(b.torque_local, s),
        attitude_mode: a.attitude_mode,
        pitch_deg: lerp_f(a.pitch_deg, b.pitch_deg),
        bank_deg: lerp_f(a.bank_deg, b.bank_deg),
        yaw_deg: lerp_f(a.yaw_deg, b.yaw_deg),
        alpha_deg: lerp_f(a.alpha_deg, b.alpha_deg),
        target_dir: Q::default()
            .slerp(Q::arc(a.target_dir, b.target_dir), s)
            .rot(a.target_dir.unit()),
        on_ground_align: a.on_ground_align,
    }
}

/// Between these times |throttle| is a single cubic, integrated exactly by RK4.
fn fuel_boundaries(keys: &[CommandKey]) -> impl Iterator<Item = f64> + '_ {
    keys.windows(2)
        .filter(|k| k[0].throttle != k[1].throttle)
        .flat_map(|k| {
            let (a, b) = (&k[0], &k[1]);
            let zero = (a.throttle * b.throttle < 0.).then(|| {
                // Invert the smoothstep in eval_command at the zero crossing.
                let s = a.throttle / (a.throttle - b.throttle);
                let u = 0.5 - ((1. - 2. * s).asin() / 3.).sin();
                a.t + (b.t - a.t) * u
            });
            [Some(a.t), zero, Some(b.t)].into_iter().flatten()
        })
}

fn atmo_density(cfg: &SolverConfig, pos: V) -> f64 {
    if !cfg.aero.enabled {
        return 0.0;
    }
    let mut rho = if let Some(gy) = cfg.ground.y {
        let h = (pos.1 - gy).max(0.0);
        cfg.aero.rho0 * (-h / cfg.aero.scale_height).exp()
    } else if cfg.bodies.is_empty() {
        let h = pos.1.max(0.0);
        cfg.aero.rho0 * (-h / cfg.aero.scale_height).exp()
    } else {
        0.0
    };
    for body in &cfg.bodies {
        if body.rho0 > 0.0 && body.atmo_height > 0.0 {
            let alt = ((pos - body.pos).len() - body.radius).max(0.0);
            if alt <= body.atmo_height * 4.0 {
                rho += body.rho0 * (-alt / body.scale_height).exp();
            }
        }
    }
    rho
}

/// Depth of the gear below `ground_y`, if it touches.
fn ground_pen(cfg: &SolverConfig, pos: V) -> Option<f64> {
    let gy = cfg.ground.y?;
    let pen = gy - (pos.1 - cfg.ground.gear_height);
    (pen > 0.0).then_some(pen)
}

/// The attitude `cmd` aims the body at in state (`pos`, `vel`, attitude `q`); `None` = free (no
/// control torque). The nose (forward_axis) goes where the mode points and the body up toward up_ref
/// (away from gravity_bodies[0], else +Y), rolled by bank_deg about the nose; a nose along that up has
/// no roll reference, so the body turns onto it by the shortest arc from `q`. A velocity mode under
/// MIN_AIM_SPEED, normal on a radial velocity and a zero target_dir aim nowhere: they hold `q`.
fn attitude_target(
    cfg: &SolverConfig,
    cmd: &CommandKey,
    pos: V,
    vel: V,
    q: Q,
    on_ground: bool,
) -> Option<Q> {
    use AttitudeMode::*;
    let up_ref = match cfg.bodies.first() {
        Some(b) if (pos - b.pos).len() > 1e-4 => (pos - b.pos).unit(),
        _ => V::Y,
    };
    let v = (vel.len() >= MIN_AIM_SPEED).then(|| vel.unit());
    let tilted = |line: V| {
        let (s, c) = cmd.alpha_deg.to_radians().sin_cos();
        let mut right = line.cross(up_ref);
        // Forward flight stays upright relative to the horizon, even in a steep climb.
        if cmd.attitude_mode == VelocityAlpha && right.len() > 1e-5 {
            let up = right.unit().cross(line).unit();
            return (line * c + up * s, up_ref);
        }
        // Pitch both axes in a tail-first descent. Rebuilding up from the
        // pitched nose would roll the target by half a turn at the vertical.
        if right.len() <= s.abs().max(1e-6) {
            // Inside the pitch cone the heading is ambiguous. Transport the
            // unbanked right axis instead of chasing a vanishing horizontal speed.
            let (sb, cb) = cmd.bank_deg.to_radians().sin_cos();
            let prev = q.rot(cfg.axes.right * cb + cfg.axes.up * sb);
            right = prev - line * prev.dot(line);
            if right.len() < 1e-6 {
                right = line.perp();
            }
        }
        let up = right.unit().cross(line);
        (line * c + up * s, up * c - line * s)
    };
    let (nose, up) = match (cmd.attitude_mode, v) {
        (Free, _) => return None,
        (Prograde, Some(v)) => (v, up_ref),
        (Retrograde, Some(v)) => (-v, up_ref),
        (VelocityAlpha, Some(v)) => tilted(v),
        (RetroAlpha, Some(v)) => tilted(-v),
        (Radial, _) => (up_ref, up_ref),
        (Normal, Some(v)) if up_ref.cross(v).len() > 1e-6 => (up_ref.cross(v).unit(), up_ref),
        (Horizon, _) => {
            let pr = cmd.pitch_deg.to_radians();
            let pr = if on_ground && cmd.on_ground_align {
                pr.max(0.0)
            } else {
                pr
            };
            let h = cfg.axes.heading(cmd.yaw_deg);
            (h * pr.cos() + V::Y * pr.sin(), V::Y)
        }
        (TargetDir, _) if cmd.target_dir.len() > 1e-6 => (cmd.target_dir.unit(), up_ref),
        (Hold | Prograde | Retrograde | VelocityAlpha | RetroAlpha | Normal | TargetDir, _) => {
            return Some(q);
        }
    };
    Some(if nose.cross(up).len() > 1e-6 {
        cfg.axes
            .quat_from_world_dir(nose, up, cmd.bank_deg.to_radians())
    } else {
        Q::arc(q.rot(cfg.axes.fwd), nose) * q
    })
}

fn eval_derivs(cfg: &SolverConfig, st: State6, t: f64) -> (Deriv6, bool, f64) {
    eval_sample(cfg, st, t, st.mass, None)
}

fn eval_sample(
    cfg: &SolverConfig,
    st: State6,
    t: f64,
    start_mass: f64,
    gravity: Option<&mut V>,
) -> (Deriv6, bool, f64) {
    let cmd = eval_command(&cfg.commands, t);
    let m = st.mass.max(cfg.dry_mass).max(1e-3);

    // 1. Gravity (uniform + inverse-square N-body)
    let mut f_world = cfg.uniform_gravity * m;
    for body in &cfg.bodies {
        let r = st.pos - body.pos;
        let dist = r.len().max(body.radius * 0.5);
        f_world = f_world - r * (body.mu * m / (dist * dist * dist));
    }

    // Only the first RK stage reports the accelerometer reading.
    if let Some(out) = gravity {
        *out = f_world * (1.0 / m);
    }

    // 2. Engine thrust + omnidirectional local/world forces (reverser clamped smoothly near zero ground speed).
    // All RK stages on the powered side of burnout include thrust, even the endpoint.
    let fueled = cfg.burn_rate <= 0.0 || start_mass > cfg.dry_mass;
    let mut throttle_eff = if fueled { cmd.throttle } else { 0.0 };
    if throttle_eff < 0.0 && cfg.ground.y.is_some() {
        let f_rot = st.q.rot(cfg.axes.fwd);
        let fwd_xz = V(f_rot.0, 0.0, f_rot.2);
        let v_fwd = if fwd_xz.len() > 1e-4 {
            st.vel.dot(fwd_xz.unit())
        } else {
            st.vel.len()
        };
        throttle_eff *= (v_fwd / 3.0).clamp(0.0, 1.0);
    }
    let thrust_local = cfg.axes.fwd * (throttle_eff * cfg.max_thrust_n) + cmd.force_local;
    f_world = f_world + st.q.rot(thrust_local) + cmd.force_world;

    // Ground contact check before aero so spoilers can dump wing lift on weight-on-wheels
    let gear_pen = ground_pen(cfg, st.pos);
    let on_ground = gear_pen.is_some();

    // 3. Aerodynamics (lift, drag, side force, dynamic damping, Sutton-Graves heat flux)
    let rho = atmo_density(cfg, st.pos);
    let mut tau_body = cmd.torque_local;
    let mut heat_flux = 0.0;
    if rho > 0.0 {
        let v_rel = st.vel - cfg.aero.wind;
        let speed = v_rel.len();
        if speed > 0.1 {
            let v_dir = v_rel * (1.0 / speed);
            let vb = st.q.inv().rot(v_rel);
            let u_fwd = vb.dot(cfg.axes.fwd);
            let w_up = vb.dot(cfg.axes.up);
            let v_side = vb.dot(cfg.axes.right);
            let alpha = (-w_up)
                .atan2(u_fwd.abs().max(0.25))
                .clamp(-cfg.aero.stall_rad, cfg.aero.stall_rad);
            let beta = v_side.atan2(speed.max(0.25));

            let q_bar = 0.5 * rho * speed * speed;
            let spoiler_dump = if on_ground && cmd.brake > 0.1 {
                1.0 - 0.85 * cmd.brake
            } else {
                1.0
            };
            let cl = (cfg.aero.cl0 + cfg.aero.cl_alpha * alpha) * spoiler_dump;
            let cd = cfg.aero.cd0
                + cfg.aero.k_ind * cl * cl
                + if on_ground { cmd.brake * 0.18 } else { 0.0 };
            let drag = v_dir * (-q_bar * cfg.aero.wing_area * cd);

            let wing_r = st.q.rot(cfg.axes.right);
            // A tail-first aim measures pitch against reversed flow. A freely
            // tumbling plate has no such aim: keep its lift continuous through broadside.
            let reverse = matches!(
                cmd.attitude_mode,
                AttitudeMode::Retrograde | AttitudeMode::RetroAlpha
            ) && u_fwd < 0.0;
            let lift_raw = wing_r.cross(if reverse { -v_dir } else { v_dir });
            let lift_dir = if lift_raw.len() > 1e-5 {
                lift_raw.unit()
            } else {
                st.q.rot(cfg.axes.up)
            };
            let lift = lift_dir * (q_bar * cfg.aero.wing_area * cl);
            let side = wing_r * (-q_bar * cfg.aero.wing_area * cfg.aero.cy_beta * beta);
            f_world = f_world + drag + lift + side;

            if cfg.aero.cm_alpha.abs() > 0.0 || cfg.aero.cn_beta.abs() > 0.0 {
                let pitch_tau =
                    cfg.axes.right * (-q_bar * cfg.aero.wing_area * cfg.aero.cm_alpha * alpha);
                let yaw_tau = cfg.axes.up * (q_bar * cfg.aero.wing_area * cfg.aero.cn_beta * beta);
                tau_body = tau_body + pitch_tau + yaw_tau;
            }
            let damp_scale =
                (rho / cfg.aero.rho0.max(1e-6)).clamp(0.0, 2.0) * (speed / 60.0).min(2.0);
            tau_body = tau_body
                - V(
                    st.omega.0 * cfg.aero.damp_rate.0 * damp_scale,
                    st.omega.1 * cfg.aero.damp_rate.1 * damp_scale,
                    st.omega.2 * cfg.aero.damp_rate.2 * damp_scale,
                );
            heat_flux = 1.74e-4 * rho.sqrt() * speed * speed * speed;
        }
    }

    // 4. Ground / Runway tricycle gear spring-damper contact & rolling/cornering traction
    if let Some(pen) = gear_pen {
        let fn_y = (cfg.ground.k_gear * pen - cfg.ground.c_gear * st.vel.1).max(0.0);
        f_world.1 += fn_y;

        let f_rot = st.q.rot(cfg.axes.fwd);
        let fwd_xz = V(f_rot.0, 0.0, f_rot.2);
        let fwd_xz = if fwd_xz.len() > 1e-4 {
            fwd_xz.unit()
        } else {
            V(0.0, 0.0, -1.0)
        };
        let lat_xz = fwd_xz.cross(V::Y).unit();
        let v_fwd = st.vel.dot(fwd_xz);
        let v_lat = st.vel.dot(lat_xz);

        let lat_mag = (cfg.ground.mu_lat * fn_y).min(m * v_lat.abs() / (3.0 * DT));
        let long_mu = cfg.ground.mu_roll + cmd.brake * cfg.ground.mu_brake;
        let long_mag = (long_mu * fn_y).min(m * v_fwd.abs() / (3.0 * DT));
        f_world = f_world
            - lat_xz * ((v_lat / 0.15).tanh() * lat_mag)
            - fwd_xz * ((v_fwd / 0.15).tanh() * long_mag);
    }

    // 5. Physical PD attitude control torque (integrated via inertia, never snapping orientation).
    // The D term damps the rate relative to the aim's own turn, the same aim AIM_RATE_DT later along
    // the current motion, so an aim that keeps turning (orbit, curved path) is tracked without lag.
    if let Some(q_tgt) = attitude_target(cfg, &cmd, st.pos, st.vel, st.q, on_ground) {
        let h = AIM_RATE_DT;
        let ahead = attitude_target(
            cfg,
            &cmd,
            st.pos + st.vel * h,
            st.vel + f_world * (h / m),
            st.q,
            on_ground,
        )
        .unwrap_or(q_tgt);
        let turn = ahead * q_tgt.inv();
        let turn_sign = if turn.1 >= 0.0 { 2.0 } else { -2.0 };
        let aim_rate = st.q.inv().rot(turn.0 * (turn_sign / h));
        let q_err = st.q.inv() * q_tgt;
        let sign = if q_err.1 >= 0.0 { 2.0 } else { -2.0 };
        let err_vec = q_err.0 * sign;
        let w = st.omega - aim_rate;
        let raw_tau = V(
            cfg.kp_att.0 * err_vec.0 - cfg.kd_att.0 * w.0,
            cfg.kp_att.1 * err_vec.1 - cfg.kd_att.1 * w.1,
            cfg.kp_att.2 * err_vec.2 - cfg.kd_att.2 * w.2,
        );
        tau_body = tau_body
            + V(
                raw_tau.0.clamp(-cfg.max_torque.0, cfg.max_torque.0),
                raw_tau.1.clamp(-cfg.max_torque.1, cfg.max_torque.1),
                raw_tau.2.clamp(-cfg.max_torque.2, cfg.max_torque.2),
            );
    }

    // 6. Rigid-body Euler rotational dynamics: domega = (tau - omega x (I * omega)) / I
    let i_omega = V(
        cfg.inertia.0 * st.omega.0,
        cfg.inertia.1 * st.omega.1,
        cfg.inertia.2 * st.omega.2,
    );
    let gyro = st.omega.cross(i_omega);
    let domega = V(
        (tau_body.0 - gyro.0) / cfg.inertia.0,
        (tau_body.1 - gyro.1) / cfg.inertia.1,
        (tau_body.2 - gyro.2) / cfg.inertia.2,
    );
    let dq_raw = st.q * Q(st.omega, 0.0);
    let dq = Q(dq_raw.0 * 0.5, dq_raw.1 * 0.5);
    // The reverser (negative throttle) burns propellant too.
    let dmass = if fueled {
        -cfg.burn_rate * cmd.throttle.abs()
    } else {
        0.0
    };

    (
        Deriv6 {
            dpos: st.vel,
            dvel: f_world * (1.0 / m),
            dq,
            domega,
            dmass,
        },
        on_ground,
        heat_flux,
    )
}

/// Split only the step that exhausts the propellant. Clamping its final mass alone
/// would still give the engine a full step of impulse.
fn advance(cfg: &SolverConfig, state: State6, t: f64, h: f64, k1: Deriv6) -> State6 {
    let rk4 = |state: State6, t: f64, h: f64, k1: Deriv6| {
        let s2 = State6::step_combine(state, k1, 0.5 * h);
        let k2 = eval_sample(cfg, s2, t + 0.5 * h, state.mass, None).0;
        let s3 = State6::step_combine(state, k2, 0.5 * h);
        let k3 = eval_sample(cfg, s3, t + 0.5 * h, state.mass, None).0;
        let s4 = State6::step_combine(state, k3, h);
        let k4 = eval_sample(cfg, s4, t + h, state.mass, None).0;

        State6 {
            pos: state.pos + (k1.dpos + k2.dpos * 2.0 + k3.dpos * 2.0 + k4.dpos) * (h / 6.0),
            vel: state.vel + (k1.dvel + k2.dvel * 2.0 + k3.dvel * 2.0 + k4.dvel) * (h / 6.0),
            q: Q(
                state.q.0 + (k1.dq.0 + k2.dq.0 * 2.0 + k3.dq.0 * 2.0 + k4.dq.0) * (h / 6.0),
                state.q.1 + (k1.dq.1 + k2.dq.1 * 2.0 + k3.dq.1 * 2.0 + k4.dq.1) * (h / 6.0),
            )
            .unit(),
            omega: state.omega
                + (k1.domega + k2.domega * 2.0 + k3.domega * 2.0 + k4.domega) * (h / 6.0),
            mass: state.mass + (k1.dmass + k2.dmass * 2.0 + k3.dmass * 2.0 + k4.dmass) * (h / 6.0),
        }
    };
    let next = rk4(state, t, h, k1);
    if next.mass >= cfg.dry_mass {
        return next;
    }

    let fuel = state.mass - cfg.dry_mass;
    let burn = if cfg.commands.len() == 1 {
        fuel / -k1.dmass
    } else {
        // Flow depends only on command time. Find the cutoff with the same RK4
        // weights as the mass update, including ramps that start at zero.
        let flow = |dt| cfg.burn_rate * eval_command(&cfg.commands, t + dt).throttle.abs();
        let (mut lo, mut hi) = (0., h);
        for _ in 0..52 {
            let dt = (lo + hi) * 0.5;
            let used = (-k1.dmass + 4. * flow(dt * 0.5) + flow(dt)) * (dt / 6.);
            if used < fuel {
                lo = dt;
            } else {
                hi = dt;
            }
        }
        hi
    };
    let mut dry = rk4(state, t, burn, k1);
    dry.mass = cfg.dry_mass;
    rk4(dry, t + burn, h - burn, eval_derivs(cfg, dry, t + burn).0)
}

// For constant angular acceleration the largest error of a linear angle between two
// samples is |Δω| Δt / 8. Aim for half the 0.1° resolution of the sample command.
const TURN_BEND: f64 = 8. * 0.05f64.to_radians();

/// RK4 sub-steps per DT step so that h·λ <= 1 for the stiffest aero rate λ at this state: the
/// drag/lift rate ρ·|v|·A·(cd + cl)/m (a light plate's drag time constant is shorter than DT) and the
/// pitch/yaw spring sqrt(q̄·A·|cm|/I). Explicit RK4 diverges past h·λ ≈ 2.8.
fn substeps(cfg: &SolverConfig, st: &State6, domega: V, h: f64) -> usize {
    const MAX: f64 = 4096.0;
    let rho = atmo_density(cfg, st.pos);
    let a = &cfg.aero;
    let v = (st.vel - a.wind).len();
    let cl = a.cl0.abs() + a.cl_alpha.abs() * a.stall_rad;
    let lin = rho * v * a.wing_area * (a.cd0 + a.k_ind * cl * cl + cl + a.cy_beta.abs())
        / st.mass.max(1e-3);
    // inertia about a body axis n of the diagonal tensor: pitch turns about `right`, yaw about `up`
    let about =
        |n: V| n.0 * n.0 * cfg.inertia.0 + n.1 * n.1 * cfg.inertia.1 + n.2 * n.2 * cfg.inertia.2;
    let q = 0.5 * rho * v * v * a.wing_area;
    let rot = (q * a.cm_alpha.abs() / about(cfg.axes.right))
        .max(q * a.cn_beta.abs() / about(cfg.axes.up))
        .sqrt();
    // Include acceleration from rest. A 10° RK4 turn loses less than 2e-6° at constant spin.
    let end = st.omega + domega * h;
    let spin = st.omega.dot(st.omega).max(end.dot(end)).sqrt() * h / 10f64.to_radians();
    let mut n = (lin.max(rot) * DT).max(spin);
    let bend = domega.len() * h * h / TURN_BEND;
    if bend > 1. {
        // Include the midpoint even when the endpoints coincide after reversing.
        n = 2. * (n.max(bend.sqrt()) * 0.5).ceil();
    }
    // NaN (a diverged state) takes one step and is reported below
    (n.ceil().clamp(1.0, MAX) as usize).max(1)
}

fn turn_budget(samples: usize) -> usize {
    crate::system::mem_budget_bytes().saturating_sub(samples * size_of::<(f64, Tr)>())
        / size_of::<(f64, Q)>()
}

const TURN_BUDGET_ERROR: &str = "6dof track and intermediate orientations exceed the working-memory budget; shorten duration_s or raise --mem-mb";

// Save the state immediately before a fixed step, including the running QA
// statistics. A displayed pose alone cannot reproduce later contact events.
#[derive(Clone, Copy)]
struct Checkpoint {
    state: State6,
    bmin: V,
    bmax: V,
    max_speed: f64,
    peak_g: f64,
    peak_heat_flux: f64,
    was_grounded: bool,
    liftoff_s: Option<f64>,
    touchdown_s: Option<f64>,
}

const INTERVAL: usize = 60;

#[derive(Eq, PartialEq, Hash)]
struct SolveKey {
    base: String,
    commands: Vec<(u64, String)>,
    duration: u64,
}

impl SolveKey {
    fn new(cfg: &mut SolverConfig, kind: &str, t0: f64, fps: f64) -> Self {
        // Compare resolved parameters: a preset can derive gravity or its
        // initial orientation from duration and commands.
        let keys = std::mem::take(&mut cfg.commands);
        let duration = std::mem::replace(&mut cfg.duration_s, 0.);
        let base = format!("{kind:?}:{t0:?}:{fps:?}:{cfg:?}");
        cfg.duration_s = duration;
        cfg.commands = keys;
        Self {
            base,
            commands: cfg
                .commands
                .iter()
                .map(|k| (k.t.to_bits(), format!("{k:?}")))
                .collect(),
            duration: duration.to_bits(),
        }
    }

    fn prefix(&self, old: &Self, available: usize) -> usize {
        if self.base != old.base {
            return 0;
        }
        let mut until = f64::from_bits(self.duration).min(f64::from_bits(old.duration));
        if self.commands != old.commands {
            // Interpolation depends on the *next* key, including its timing.
            let Some((t, _)) = self
                .commands
                .iter()
                .zip(&old.commands)
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a)
                .last()
            else {
                return 0;
            };
            until = until.min(f64::from_bits(*t));
        }
        // Strictly before any changed interpolation boundary or partial last step.
        let mut n = available.min((until / DT / INTERVAL as f64) as usize);
        while n > 0 && (n * INTERVAL) as f64 * DT >= until {
            n -= 1;
        }
        n
    }
}

struct Bake {
    key: std::sync::Arc<SolveKey>,
    trajectory: Trajectory6Dof,
    checkpoints: Vec<Checkpoint>,
}

type Cache = crate::bake_cache::BakeCache<std::sync::Arc<SolveKey>, Bake>;

pub fn solve(j: &J, qa_fps: f64, fallback_duration_s: f64) -> R<Trajectory6Dof> {
    static CACHE: Cache = Cache::new();
    let t0 = j["t0"].opt_f(0.0)?;
    if !t0.is_finite() || t0 < 0.0 {
        return fail("6dof t0 must be a finite number >= 0");
    }
    let mut cfg = build_config(j, fallback_duration_s)?;
    let kind = j["kind"].s().unwrap_or("free_6dof");
    let limit = crate::system::cache_budget().shared;
    if limit == 0 || cfg.duration_s / DT * size_of::<(f64, Tr)>() as f64 > limit as f64 {
        return integrate(&cfg, kind, qa_fps, t0, None, &mut Vec::new(), false);
    }
    let key = std::sync::Arc::new(SolveKey::new(&mut cfg, kind, t0, qa_fps));
    let (bake, hit) = CACHE.get_or_bake(
        key.clone(),
        limit,
        || {
            let old = CACHE.get_matching(|k, b| key.prefix(k, b.checkpoints.len()));
            let resume = old
                .as_deref()
                .map(|b| (b, key.prefix(&b.key, b.checkpoints.len())));
            let mut checkpoints = Vec::new();
            let trajectory = integrate(&cfg, kind, qa_fps, t0, resume, &mut checkpoints, true)?;
            Ok(Bake {
                key,
                trajectory,
                checkpoints,
            })
        },
        |k, b| {
            size_of::<SolveKey>()
                + k.base.capacity()
                + k.commands.capacity() * size_of::<(u64, String)>()
                + k.commands.iter().map(|(_, s)| s.capacity()).sum::<usize>()
                + b.checkpoints.capacity() * size_of::<Checkpoint>()
                + b.trajectory.samples.capacity() * size_of::<(f64, Tr)>()
                + b.trajectory.turns.capacity() * size_of::<(f64, Q)>()
                + b.trajectory.report.footprint()
                + b.trajectory.bodies.capacity() * size_of::<BodyPass>()
        },
    )?;
    crate::system::cache_event(if hit { "motion6_hit" } else { "motion6_miss" });
    if bake.trajectory.turns.len() > turn_budget(bake.trajectory.samples.len()) {
        return fail(TURN_BUDGET_ERROR);
    }
    Ok(bake.trajectory.clone())
}

fn integrate(
    cfg: &SolverConfig,
    kind: &str,
    qa_fps: f64,
    t0: f64,
    resume: Option<(&Bake, usize)>,
    checkpoints: &mut Vec<Checkpoint>,
    retain: bool,
) -> R<Trajectory6Dof> {
    let steps = (cfg.duration_s / DT).ceil().max(1.0) as usize;
    let mut samples = Vec::with_capacity(steps + 1);
    let mut turns = Vec::new();
    let max_turns = turn_budget(steps + 1);
    let initial = cfg.initial;
    let cp = if let Some((old, n)) = resume {
        crate::system::cache_event("motion6_resume");
        let end = (n * INTERVAL) as f64 * DT;
        let old_turns = &old.trajectory.turns;
        let keep = old_turns.partition_point(|(t, _)| *t < end);
        if keep > max_turns {
            return fail(TURN_BUDGET_ERROR);
        }
        turns = old_turns[..keep].to_vec();
        samples.extend_from_slice(&old.trajectory.samples[..n * INTERVAL]);
        checkpoints.extend_from_slice(&old.checkpoints[..n - 1]);
        old.checkpoints[n - 1]
    } else {
        Checkpoint {
            state: initial,
            bmin: initial.pos,
            bmax: initial.pos,
            max_speed: initial.vel.len(),
            peak_g: 0.,
            peak_heat_flux: 0.,
            was_grounded: false,
            liftoff_s: None,
            touchdown_s: None,
        }
    };
    let Checkpoint {
        mut state,
        mut bmin,
        mut bmax,
        mut max_speed,
        mut peak_g,
        mut peak_heat_flux,
        mut was_grounded,
        mut liftoff_s,
        mut touchdown_s,
    } = cp;
    // A single cursor for the whole solve, including multiple keys inside one tick.
    let from = samples.len() as f64 * DT;
    let first = cfg
        .commands
        .partition_point(|k| k.t <= from)
        .saturating_sub(1);
    let mut boundaries = fuel_boundaries(&cfg.commands[first..]).peekable();
    for step in samples.len()..=steps {
        if step % INTERVAL == 0 {
            crate::system::check_canceled()?;
            if retain && step != 0 {
                checkpoints.push(Checkpoint {
                    state,
                    bmin,
                    bmax,
                    max_speed,
                    peak_g,
                    peak_heat_flux,
                    was_grounded,
                    liftoff_s,
                    touchdown_s,
                });
            }
        }
        let t = (step as f64 * DT).min(cfg.duration_s);
        samples.push((
            t,
            Tr {
                t: state.pos,
                q: state.q,
                s: V(1.0, 1.0, 1.0),
            },
        ));
        bmin = V(
            bmin.0.min(state.pos.0),
            bmin.1.min(state.pos.1),
            bmin.2.min(state.pos.2),
        );
        bmax = V(
            bmax.0.max(state.pos.0),
            bmax.1.max(state.pos.1),
            bmax.2.max(state.pos.2),
        );

        let mut gravity = V::default();
        let (k1, grounded, hflux) = eval_sample(cfg, state, t, state.mass, Some(&mut gravity));
        if grounded && !was_grounded && step > 2 && touchdown_s.is_none() {
            touchdown_s = Some(t);
        }
        if !grounded && was_grounded && liftoff_s.is_none() {
            liftoff_s = Some(t);
        }
        was_grounded = grounded;
        max_speed = max_speed.max(state.vel.len());
        peak_g = peak_g.max((k1.dvel - gravity).len() / 9.80665);
        peak_heat_flux = peak_heat_flux.max(hflux);

        if step == steps {
            break;
        }
        let h = ((step + 1) as f64 * DT).min(cfg.duration_s) - t;
        if h <= 1e-12 {
            break;
        }
        let n = substeps(cfg, &state, k1.domega, h);
        let h = h / n as f64;
        let mut anchor = state;
        let mut anchor_t = t;
        for i in 0..n {
            let t = t + i as f64 * h;
            let mut k1 = if i == 0 {
                k1
            } else {
                eval_derivs(cfg, state, t).0
            };
            let previous = state;
            let mut at = t;
            while cfg.burn_rate > 0.
                && state.mass > cfg.dry_mass
                && let Some(next) = boundaries.next_if(|time| *time < t + h)
            {
                if next > at {
                    crate::system::check_canceled()?;
                    state = advance(cfg, state, at, next - at, k1);
                    at = next;
                    k1 = eval_derivs(cfg, state, at).0;
                }
            }
            state = advance(cfg, state, at, h - (at - t), k1);
            // Store the preceding RK4 pose before a half-turn or a rate change that
            // would be lost by SLERP. Constant spin still needs only the half-turn split.
            if anchor.q.dot(state.q) <= 0.
                || (i > 0 && (state.omega - anchor.omega).len() * (t + h - anchor_t) > TURN_BEND)
            {
                if previous.q.dot(state.q) <= 0. {
                    return fail(&format!(
                        "6dof rotation reaches a half-turn in one RK4 substep at t = {t} s"
                    ));
                }
                if turns.len() == turns.capacity() {
                    if turns.len() == max_turns {
                        return fail(TURN_BUDGET_ERROR);
                    }
                    turns.reserve_exact(turns.len().max(4).min(max_turns - turns.len()));
                }
                turns.push((t, previous.q));
                anchor = previous;
                anchor_t = t;
            }
        }
    }

    // O(1) on success; scans the samples only to name where a run diverged
    let finite = |p: V, q: Q| p.a().into_iter().chain(q.a()).all(f64::is_finite);
    if !(finite(state.pos, state.q) && state.vel.a().into_iter().all(f64::is_finite)) {
        let t = samples
            .iter()
            .find(|(_, tr)| !finite(tr.t, tr.q))
            .map_or(cfg.duration_s, |(t, _)| *t);
        return fail(&format!(
            "6dof trajectory became non-finite at t = {t} s: the fixed 1/120 s RK4 step cannot follow it (an orbit period below about 0.02 s, or a force past f64 range)"
        ));
    }
    let fps = qa_fps.max(1.0);
    let n_frames = (cfg.duration_s * fps).round().max(1.0) as usize + 1;
    let frame_pts: Vec<V> = (0..n_frames)
        .map(|f| {
            // Match the rendered track between ticks, including its short final tick.
            let t = f as f64 / fps;
            let i = ((t / DT) as usize).min(samples.len() - 1);
            let (ta, a) = samples[i];
            match samples.get(i + 1) {
                Some(&(tb, b)) if tb > ta => a.t.lerp(b.t, ((t - ta) / (tb - ta)).clamp(0., 1.)),
                _ => a.t,
            }
        })
        .collect();
    let arc = analyze_trajectory(&frame_pts, fps, &BTreeSet::new());
    let bodies: Vec<(V, f64)> = cfg.bodies.iter().map(|b| (b.pos, b.radius)).collect();
    let passes = body_passes(samples.iter().map(|(t, tr)| (*t, tr.t)), &bodies);

    let mut ticks = samples.iter().map(|(t, tr)| (*t, tr.q)).peekable();
    let mut extra = turns.iter().copied().peekable();
    let attitudes = std::iter::from_fn(|| {
        let t = ticks.peek()?.0;
        if extra.peek().is_some_and(|s| s.0 < t) {
            extra.next()
        } else {
            ticks.next()
        }
    });
    let mut report = obj([
        ("kind", st(kind)),
        ("duration_s", J::Num(cfg.duration_s)),
        ("substeps", num(steps)),
        ("initial_speed_m_s", J::Num(cfg.initial.vel.len())),
        ("final_speed_m_s", J::Num(state.vel.len())),
        ("max_speed_m_s", J::Num(max_speed)),
        ("final_pos", nums(state.pos.a())),
        ("peak_g", J::Num(peak_g)),
        ("peak_heat_flux", J::Num(peak_heat_flux)),
        ("arc_qa", arc.to_json()),
        (
            "attitude",
            super::attitude(attitudes.map(|(t, q)| (t0 + t, q))),
        ),
        (
            "bodies",
            arr(passes.iter().enumerate().map(|(i, p)| p.to_json(i, t0))),
        ),
    ]);
    if let Some(ls) = liftoff_s {
        report["liftoff_s"] = J::Num(ls);
        report["liftoff_frame"] = num((ls * fps).round() as usize);
    }
    if let Some(ts) = touchdown_s {
        report["touchdown_s"] = J::Num(ts);
        report["touchdown_frame"] = num((ts * fps).round() as usize);
    }

    Ok(Trajectory6Dof {
        t0,
        duration_s: cfg.duration_s,
        samples,
        turns,
        bounds_min: bmin,
        bounds_max: bmax,
        report,
        bodies: passes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_motion_has_uniform_arc_spacing_between_ticks() -> R<()> {
        let spec = parse(br#"{"kind":"free_6dof","gravity":[0,0,0],"vel":[10,0,0]}"#)?;
        for fps in [24., 25., 50., 240.] {
            let traj = solve(&spec, fps, 1.)?;
            let peak = traj.report["arc_qa"]["peak_spacing_m"].f()?;
            assert!((peak - 10. / fps).abs() < 1e-8, "{fps}: {peak}");
        }
        Ok(())
    }

    #[test]
    fn fast_spin_keeps_its_direction_between_ticks_and_its_reported_rate() -> R<()> {
        let mut spec = parse(br#"{"t0":0.25,"duration_s":1.603,"rot_deg":[30,0,0]}"#)?;
        let initial = Q::from_euler_zyx_deg(V(30., 0., 0.));
        for rate in [
            480., 14400., 21599., -21600., 21601., -24000., 43200., 86400.,
        ] {
            spec["omega_deg_s"] = nums([0., 0., rate]);
            let track = solve(&spec, 240., 2.)?;
            assert_eq!(track.samples.len(), 194);
            assert_eq!(track.turns.is_empty(), rate.abs() <= 21600.);
            let peak = track.report["attitude"]["peak_rate_deg_s"].f()?;
            assert!((peak - rate.abs()).abs() <= 1., "{rate}: {peak}");
            for t in [0., DT / 2., DT * 0.77, 0.501, 1.6, 1.601, 1.603] {
                let actual = track.sample(track.t0 + t).q;
                let expected = initial * Q::from_euler_zyx_deg(V(0., 0., rate * t));
                let err = angle_deg(actual.rot(V::Y), expected.rot(V::Y));
                assert!(err < 0.03, "{rate} deg/s at {t}: {err}°");
            }
        }
        Ok(())
    }

    #[test]
    fn a_spin_reversing_within_one_tick_keeps_its_peak_and_interior_poses() -> R<()> {
        let spec = parse(
            br#"{"inertia":[1,1,1],"omega_deg_s":[0,0,36000],
            "commands":[{"t":0,"torque_local":[0,0,-150796.44737231007]}]}"#,
        )?;
        let track = solve(&spec, 240., DT)?;
        assert_eq!(track.samples.len(), 2);
        assert!((1..=40).contains(&track.turns.len()));
        for u in [0., 0.23, 0.5, 0.77, 1.] {
            let expected = Q::from_euler_zyx_deg(V(0., 0., 300. * u * (1. - u)));
            let err = angle_deg(track.sample(DT * u).q.rot(V::Y), expected.rot(V::Y));
            assert!(err < 0.05, "u={u}: {err}°");
        }
        // The report measures a finite interval, just below the instantaneous 36000°/s.
        let peak = track.report["attitude"]["peak_rate_deg_s"].f()?;
        assert!((35000. ..=36000.).contains(&peak), "{peak}");
        Ok(())
    }

    #[test]
    fn short_runway_programs_keep_commands_in_time_order() -> R<()> {
        for kind in ["glideslope_landing", "runway_takeoff"] {
            let spec = parse(format!(r#"{{"kind":"{kind}"}}"#).as_bytes())?;
            for duration in [0.1, 0.5, 1.6, 0.7 / 0.42, 2.0, 10.0] {
                let cfg = build_config(&spec, duration)?;
                assert!(cfg.commands.windows(2).all(|w| w[0].t <= w[1].t));
                assert_eq!(cfg.commands.last().unwrap().t, duration);
            }
        }
        Ok(())
    }

    #[test]
    fn peak_g_excludes_all_gravitational_acceleration() -> R<()> {
        let j = parse(
            br#"{"kind":"free_6dof","pos":[0,100,0],"gravity":[0,-1,0],
            "gravity_bodies":[{"radius":10,"mu":98066.5}]}"#,
        )?;
        let traj = solve(&j, 24., 0.1)?;
        assert!(traj.report["peak_g"].f()? < 1e-10);
        Ok(())
    }

    #[test]
    fn late_edit_restores_motion_and_qa_from_a_common_checkpoint() -> R<()> {
        let mut spec = parse(br#"{"kind":"free_6dof","duration_s":3.12,"omega_deg_s":[0,0,24000],"commands":[{"t":0},{"t":1.5},{"t":2.9,"force_world":[0,4,0]}]}"#)?;
        let mut cfg = build_config(&spec, 1.)?;
        let old_key = SolveKey::new(&mut cfg, "free_6dof", 0., 24.);
        let mut checkpoints = Vec::new();
        let trajectory = integrate(&cfg, "free_6dof", 24., 0., None, &mut checkpoints, true)?;
        let old = Bake {
            key: std::sync::Arc::new(old_key),
            trajectory,
            checkpoints,
        };
        spec["commands"] = parse(br#"[{"t":0},{"t":1.5},{"t":2.9,"force_world":[0,6,0]}]"#)?;
        let mut cfg = build_config(&spec, 1.)?;
        let key = SolveKey::new(&mut cfg, "free_6dof", 0., 24.);
        let prefix = key.prefix(&old.key, old.checkpoints.len());
        assert_eq!(prefix, 2);
        let resumed = integrate(
            &cfg,
            "free_6dof",
            24.,
            0.,
            Some((&old, prefix)),
            &mut Vec::new(),
            true,
        )?;
        let cold = integrate(&cfg, "free_6dof", 24., 0., None, &mut Vec::new(), false)?;
        assert_eq!(resumed.report, cold.report);
        assert!(!resumed.turns.is_empty());
        assert_eq!(format!("{:?}", resumed.turns), format!("{:?}", cold.turns));
        assert_eq!(
            format!("{:?}", resumed.samples),
            format!("{:?}", cold.samples)
        );
        assert_ne!(resumed.report, old.trajectory.report);
        cfg.initial.pos = V::Y;
        assert_eq!(
            SolveKey::new(&mut cfg, "free_6dof", 0., 24.).prefix(&key, 10),
            0
        );
        Ok(())
    }

    #[test]
    fn orbital_circular_conserves_radius_and_no_kinks() -> R<()> {
        let spec = parse(
            br#"{
            "kind": "orbital",
            "duration_s": 12.5,
            "body_pos": [0.0, 0.0, 0.0],
            "body_radius": 36.0,
            "orbit_radius": 47.0,
            "orbit_period_s": 12.5,
            "bank_deg": -25.0
        }"#,
        )?;
        let traj = solve(&spec, 24.0, 12.5)?;
        let max_err = traj
            .samples
            .iter()
            .map(|(_, tr)| (tr.t.len() - 47.0).abs() / 47.0)
            .fold(0.0_f64, f64::max);
        assert!(max_err < 1e-3, "orbit radius drift {max_err}");
        assert_eq!(traj.report["arc_qa"]["kink_count"].u()?, 0);
        // the 47 m orbit clears the radius-36 body by 11 m all the way round
        let body = &traj.report["bodies"].items()?[0];
        assert!(
            (body["min_altitude_m"].f()? - 11.0).abs() < 0.1,
            "{}",
            body.dump()
        );
        assert_eq!(body["impact_t_s"], J::Null);
        assert!(traj.warnings("orbiter").is_empty());
        // Full 360 orbit ends close to initial position.
        let p0 = traj.samples.first().unwrap().1.t;
        let p1 = traj.samples.last().unwrap().1.t;
        assert!((p1 - p0).len() < 1.5, "start {:?} vs end {:?}", p0, p1);
        Ok(())
    }

    #[test]
    fn a_track_into_a_gravity_body_is_reported_and_warned() -> R<()> {
        // Thrown at the radius-5 body from 20 m out at 30 m/s: it is below the surface within 0.5 s.
        let spec = parse(
            br#"{"kind": "free_6dof", "duration_s": 1, "t0": 2, "pos": [20, 0, 0], "vel": [-30, 0, 0],
            "gravity_bodies": [{"pos": [0, 0, 0], "mu": 1000, "radius": 5}]}"#,
        )?;
        let traj = solve(&spec, 24.0, 1.0)?;
        let body = &traj.report["bodies"].items()?[0];
        assert!(body["min_altitude_m"].f()? < 0.);
        // times are on the actor clock: t0 + solve time
        let impact = body["impact_t_s"].f()?;
        assert!(impact > 2.0 && impact < 2.5, "{impact}");
        let warnings = traj.warnings("actor 'rock' motion_6dof");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].starts_with(
            "actor 'rock' motion_6dof: the track goes below the surface of body 0 (radius 5 m)"
        ));
        Ok(())
    }

    #[test]
    fn runway_takeoff_accelerates_and_lifts_off_monotonically() -> R<()> {
        let spec = parse(
            br#"{
            "kind": "runway_takeoff",
            "duration_s": 10.5,
            "twr": 1.35,
            "vr_m_s": 38.0,
            "climb_alpha_deg": 14.0
        }"#,
        )?;
        let traj = solve(&spec, 24.0, 10.5)?;
        assert!(traj.report["liftoff_frame"].u()? > 0);
        assert_eq!(traj.report["arc_qa"]["kink_count"].u()?, 0);
        assert!(traj.samples.last().unwrap().1.t.1 > 20.0);
        // Forward motion only (-Z), never moving backward along +Z.
        for w in traj.samples.windows(2) {
            let dz = w[1].1.t.2 - w[0].1.t.2;
            assert!(dz <= 1e-6, "unexpected backward dz={dz}");
        }
        Ok(())
    }

    #[test]
    fn glideslope_landing_flares_and_stops_forward() -> R<()> {
        let spec = parse(
            br#"{
            "kind": "glideslope_landing",
            "duration_s": 10.5,
            "approach_speed_m_s": 48.0,
            "glideslope_deg": 6.0
        }"#,
        )?;
        let traj = solve(&spec, 24.0, 10.5)?;
        assert!(traj.report["touchdown_frame"] != J::Null);
        assert_eq!(traj.report["arc_qa"]["kink_count"].u()?, 0);
        assert!(traj.report["final_speed_m_s"].f()? < 6.0);
        // Heading remains forward (-Z) across the entire approach and rollout (zero 180-deg flip).
        for (t, tr) in &traj.samples {
            let fwd = tr.q.rot(V(0.0, 0.0, -1.0));
            assert!(
                fwd.dot(V(0.0, 0.0, -1.0)) > 0.7,
                "heading flipped at t={t}: {:?}",
                fwd
            );
        }
        Ok(())
    }

    #[test]
    fn reentry_decelerates_with_heating_and_non_robotic_curve() -> R<()> {
        let spec = parse(
            br#"{
            "kind": "reentry",
            "duration_s": 9.5,
            "entry_speed_m_s": 280.0,
            "entry_angle_deg": 14.0,
            "alpha_deg": 32.0
        }"#,
        )?;
        let traj = solve(&spec, 24.0, 9.5)?;
        let v0 = traj.report["initial_speed_m_s"].f()?;
        let v1 = traj.report["final_speed_m_s"].f()?;
        assert!(v1 < v0 * 0.75, "expected drag deceleration: {v0} -> {v1}");
        assert!(traj.report["peak_heat_flux"].f()? > 100.0);
        assert!(!traj.report["arc_qa"]["robotic_linear"].flag()?);
        Ok(())
    }

    #[test]
    fn commands_keep_omitted_fields_and_switch_mode_at_the_key_time() -> R<()> {
        let spec = parse(
            br#"{"kind": "free_6dof", "duration_s": 4.0, "mass": 100.0, "commands": [
                {"t": 0.0, "throttle": 1.0, "attitude_mode": "target_dir", "target_dir": [1.0, 0.0, 0.0]},
                {"t": 2.0, "attitude_mode": "free"}
            ]}"#,
        )?;
        let cfg = build_config(&spec, 4.0)?;
        let before = eval_command(&cfg.commands, 1.99);
        let after = eval_command(&cfg.commands, 2.0);
        assert_eq!(before.attitude_mode, AttitudeMode::TargetDir);
        assert_eq!(after.attitude_mode, AttitudeMode::Free);
        assert_eq!((before.throttle, after.throttle), (1.0, 1.0));
        assert!((after.target_dir - V(1.0, 0.0, 0.0)).len() < 1e-12);
        Ok(())
    }

    #[test]
    fn top_level_attitude_mode_steers_free_6dof() -> R<()> {
        let spec = parse(
            br#"{"kind": "free_6dof", "duration_s": 4.0, "mass": 100.0,
                "attitude_mode": "target_dir", "target_dir": [1.0, 0.0, 0.0]}"#,
        )?;
        let nose = solve(&spec, 24.0, 4.0)?
            .sample(4.0)
            .q
            .rot(V(0.0, 0.0, -1.0));
        assert!(nose.dot(V(1.0, 0.0, 0.0)) > 0.99, "nose {nose:?}");
        Ok(())
    }

    fn angle_deg(a: V, b: V) -> f64 {
        (a.dot(b) / (a.len() * b.len()))
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees()
    }

    #[test]
    fn velocity_modes_settle_at_their_angle_to_a_straight_velocity() -> R<()> {
        // Coasting along +X with the nose starting 90 deg off; every mode has settled by t = 4 s.
        for (mode, extra, speed, want) in [
            ("prograde", "", 10.0, 0.0),
            ("retrograde", "", 10.0, 180.0),
            // slow but moving still aims (under 0.25 m/s it used to get no torque at all)
            ("retrograde", "", 0.2, 180.0),
            ("velocity_alpha", r#", "alpha_deg": 20"#, 10.0, 20.0),
            ("retrograde", r#", "forward_axis": "+y""#, 10.0, 180.0),
        ] {
            let json = format!(
                r#"{{"duration_s": 4, "mass": 100, "vel": [{speed}, 0, 0], "attitude_mode": "{mode}"{extra}}}"#
            );
            let spec = parse(json.as_bytes())?;
            let fwd = forward_axis(spec["forward_axis"].s().unwrap_or("-z"))?;
            let nose = solve(&spec, 24.0, 4.0)?.sample(4.0).q.rot(fwd);
            let got = angle_deg(nose, V(1.0, 0.0, 0.0));
            assert!((got - want).abs() < 0.5, "{json}: {got} deg");
        }
        Ok(())
    }

    #[test]
    fn hold_stops_the_spin_and_a_body_at_rest_keeps_its_attitude() -> R<()> {
        // kd_att damps 30 deg/s about Y with rate 6.5/s: still by t = 3.5 s.
        let spin = parse(
            br#"{"duration_s": 4, "mass": 100, "omega_deg_s": [0, 30, 0], "attitude_mode": "hold"}"#,
        )?;
        let traj = solve(&spin, 24.0, 4.0)?;
        let nose = |t: f64| traj.sample(t).q.rot(V(0.0, 0.0, -1.0));
        assert!(angle_deg(nose(3.5), nose(4.0)) < 0.01);
        // At rest the velocity has no direction: retrograde holds the rot_deg attitude.
        let rest = parse(
            br#"{"duration_s": 2, "mass": 100, "rot_deg": [0, 30, 0], "attitude_mode": "retrograde"}"#,
        )?;
        let q0 = Q::from_euler_zyx_deg(V(0.0, 30.0, 0.0));
        assert!(solve(&rest, 24.0, 2.0)?.sample(2.0).q.dot(q0).abs() > 1.0 - 1e-12);
        Ok(())
    }

    #[test]
    fn orbit_modes_track_the_turning_aim_without_lag() -> R<()> {
        // 47 m circular orbit, period 12.5 s: every aim turns at 29 deg/s, which a plain PD trails by
        // kd/kp * rate (about 14 deg). Once the start transient has decayed the nose holds within 1 deg.
        for mode in ["prograde", "retrograde", "radial", "normal"] {
            let json = format!(
                r#"{{"kind": "orbital", "duration_s": 12.5, "orbit_radius": 47, "orbit_period_s": 12.5, "attitude_mode": "{mode}"}}"#
            );
            let traj = solve(&parse(json.as_bytes())?, 24.0, 12.5)?;
            for i in 0..=16 {
                let t = 4.0 + 0.5 * i as f64;
                let r = traj.sample(t).t;
                let v = traj.sample(t + DT).t - traj.sample(t - DT).t;
                let want = match mode {
                    "prograde" => v,
                    "retrograde" => -v,
                    "radial" => r,
                    _ => r.cross(v),
                };
                let got = angle_deg(traj.sample(t).q.rot(V(0.0, 0.0, -1.0)), want);
                assert!(got < 1.0, "{mode} at t={t}: {got} deg off");
            }
        }
        Ok(())
    }

    #[test]
    fn preset_kinds_start_at_their_first_aim() -> R<()> {
        for (json, want) in [
            (r#"{"kind": "reentry", "duration_s": 9.5}"#, 32.0),
            (
                r#"{"kind": "reentry", "duration_s": 9.5, "retrograde": true}"#,
                148.0,
            ),
            (
                r#"{"kind": "orbital", "duration_s": 12.5, "attitude_mode": "retrograde"}"#,
                180.0,
            ),
            (r#"{"kind": "glideslope_landing", "duration_s": 10.5}"#, 4.5),
        ] {
            let cfg = build_config(&parse(json.as_bytes())?, 10.0)?;
            let got = angle_deg(cfg.initial.q.rot(cfg.axes.fwd), cfg.initial.vel);
            assert!((got - want).abs() < 1e-4, "{json}: {got} deg");
        }
        Ok(())
    }

    #[test]
    fn vertical_entry_keeps_the_commanded_pitch() -> R<()> {
        for reverse in [true, false] {
            let json = format!(
                r#"{{"kind":"reentry","duration_s":9.5,"entry_angle_deg":90,"retrograde":{reverse}}}"#
            );
            let cfg = build_config(&parse(json.as_bytes())?, 10.0)?;
            let nose = cfg.initial.q.rot(cfg.axes.fwd);
            let line = cfg.initial.vel * if reverse { -1.0 } else { 1.0 };
            let got = angle_deg(nose, line);
            assert!((got - 32.0).abs() < 1e-4, "{json}: {got} deg");
        }
        Ok(())
    }

    #[test]
    fn retrograde_reentry_never_turns_round() -> R<()> {
        // Heat shield first: the nose stays alpha_deg (32 -> 17.6) above the reversed velocity.
        let spec = parse(br#"{"kind": "reentry", "duration_s": 9.5, "retrograde": true}"#)?;
        let traj = solve(&spec, 24.0, 9.5)?;
        for w in traj.samples.windows(2) {
            let nose = w[0].1.q.rot(V(0.0, 0.0, -1.0));
            let angle = angle_deg(nose, w[1].1.t - w[0].1.t);
            assert!(angle > 120.0, "t={}: {angle} deg", w[0].0);
        }
        Ok(())
    }

    #[test]
    fn horizon_yaw_is_a_held_heading_from_the_authored_nose() -> R<()> {
        // yaw_deg turns forward_axis about +Y like rot_deg's Y (yaw 0 keeps the authored heading,
        // QA #AQ saw a +x nose swing about 90 deg onto -Z). It is a target: thrust and gravity move
        // the body while the nose holds it, settled well inside 0.5 deg from t = 3 s.
        for (axis, fwd) in [
            ("-z", V(0.0, 0.0, -1.0)),
            ("+x", V(1.0, 0.0, 0.0)),
            ("+z", V(0.0, 0.0, 1.0)),
        ] {
            let json = format!(
                r#"{{"duration_s": 8, "mass": 100, "forward_axis": "{axis}", "gravity": [0, -9.81, 0],
                "attitude_mode": "horizon", "yaw_deg": 30, "commands": [{{"t": 0, "throttle": 0.3}}]}}"#
            );
            let traj = solve(&parse(json.as_bytes())?, 24.0, 8.0)?;
            let want = Q::from_euler_zyx_deg(V(0.0, 30.0, 0.0)).rot(fwd);
            for i in 0..=10 {
                let t = 3.0 + 0.5 * i as f64;
                let got = angle_deg(traj.sample(t).q.rot(fwd), want);
                assert!(
                    got < 0.5,
                    "forward_axis {axis} at t={t}: {got} deg off yaw 30"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn target_dir_turns_between_opposite_keys() -> R<()> {
        let spec = parse(
            br#"{"duration_s": 4, "commands": [
                {"t": 0, "attitude_mode": "target_dir", "target_dir": [1, 0, 0]},
                {"t": 2, "target_dir": [-1, 0, 0]}]}"#,
        )?;
        let cfg = build_config(&spec, 4.0)?;
        for t in [0.5, 1.0, 1.5] {
            let d = eval_command(&cfg.commands, t).target_dir;
            assert!((d.len() - 1.0).abs() < 1e-9, "t={t}: {d:?}");
        }
        // halfway through the ease it points 90 deg from both keys
        let mid = eval_command(&cfg.commands, 1.0).target_dir;
        assert!(mid.0.abs() < 1e-9, "{mid:?}");
        Ok(())
    }

    #[test]
    #[allow(clippy::err_expect)]
    fn fields_the_kind_does_not_read_are_rejected() -> R<()> {
        for (json, needle) in [
            (
                r#"{"kind": "free_6dof", "vr_m_s": 40}"#,
                "ignores field 'vr_m_s'",
            ),
            (
                r#"{"kind": "glideslope_landing", "bank_deg": 5}"#,
                "ignores field 'bank_deg'",
            ),
            (
                r#"{"kind": "runway_takeoff", "attitude_mode": "free"}"#,
                "ignores field 'attitude_mode'",
            ),
            (
                r#"{"kind": "runway_takeoff", "commands": [{"t": 0, "throttle": 1}]}"#,
                "does not take commands",
            ),
            (
                r#"{"kind": "orbital", "body_pos": [0, 0, 0], "gravity_bodies": [{"mu": 1000, "radius": 5}]}"#,
                "ignores body_pos",
            ),
        ] {
            let e = build_config(&parse(json.as_bytes())?, 4.0)
                .err()
                .expect(needle)
                .to_string();
            assert!(e.contains(needle), "{e}");
        }
        Ok(())
    }

    #[test]
    #[allow(clippy::err_expect)]
    fn duration_is_limited_by_working_memory_not_a_fixed_cap() -> R<()> {
        assert!(build_config(&parse(br#"{"duration_s": 601}"#)?, 4.0).is_ok());
        let e = build_config(&parse(br#"{"duration_s": 1000000000}"#)?, 4.0)
            .err()
            .expect("over budget")
            .to_string();
        assert!(e.contains("working-memory budget"), "{e}");
        Ok(())
    }

    #[test]
    fn t0_delays_the_solve() -> R<()> {
        let spec = parse(br#"{"t0": 2.0, "duration_s": 2.0, "vel": [1.0, 0.0, 0.0]}"#)?;
        let traj = solve(&spec, 24.0, 2.0)?;
        assert!(traj.sample(1.0).t.len() < 1e-12);
        assert!((traj.sample(3.0).t.0 - 1.0).abs() < 1e-6);
        Ok(())
    }

    #[test]
    fn thrust_stops_when_the_propellant_is_gone() -> R<()> {
        // 10 kg of propellant at 1 kg/s: the engine runs 10 s, then the body coasts.
        let spec = parse(
            br#"{"duration_s": 20.0, "mass": 100.0, "dry_mass": 90.0, "burn_rate": 1.0,
                "commands": [{"t": 0.0, "throttle": 1.0}]}"#,
        )?;
        let traj = solve(&spec, 24.0, 20.0)?;
        let speed = |t: f64| (traj.sample(t + 1.0).t - traj.sample(t).t).len();
        assert!(speed(5.0) > 0.0 && speed(12.0) > speed(5.0));
        assert!((speed(17.0) - speed(12.0)).abs() < 1e-6 * speed(12.0));
        Ok(())
    }

    #[test]
    fn burnout_gives_only_the_available_impulse_in_either_direction() -> R<()> {
        let mut spec =
            parse(br#"{"dry_mass":1.5,"burn_rate":1,"max_thrust_n":6,"forward_axis":"+x"}"#)?;
        for (fuel, duration, throttle) in [
            (0., 1., -1.),
            (1e-6, 100., -1.),
            (1e-6, 100., 1.),
            (1e-6, 1., 0.),
            (0.004, DT, 1.),
            (DT, 1., -1.),
            (0.5, 0.49999, 1.),
            (0.5, 0.5, -1.),
            (0.5, 0.50001, 1.),
            (0.5, 1., 1.),
        ] {
            spec["mass"] = J::Num(1.5 + fuel);
            spec["commands"] = arr([obj([("t", J::Num(0.)), ("throttle", J::Num(throttle))])]);
            let track = solve(&spec, 60., duration)?;
            // Integrate v(t) = 6 ln(m0 / m(t)) to burnout, then coast at that speed.
            let burn = fuel.min(duration * throttle.abs());
            let dry = 1.5 + fuel - burn;
            let speed = 6. * (burn / dry).ln_1p();
            let x = throttle * (6. * burn - dry * speed + (duration - burn) * speed);
            assert!((track.report["final_speed_m_s"].f()? - speed).abs() < 1e-9);
            assert!(
                (track.sample(duration).t.0 - x).abs() < 1e-9,
                "{fuel} {duration} {throttle}"
            );
        }
        Ok(())
    }

    #[test]
    fn burnout_follows_the_throttle_ramp_even_from_rest_and_through_reverse() -> R<()> {
        let mut spec =
            parse(br#"{"dry_mass":1.5,"burn_rate":1,"max_thrust_n":6,"forward_axis":"+x"}"#)?;
        for (fuel, start, end, span) in [
            (1e-6, 0., 1., 1.),
            (0.123, 0., -1., 1.),
            (0.25, 0.75, 0.25, 1.),
            (0.5, 1., -1., 1.),
            (0.5, 1., -1., 0.99),
            (0.5, 1., -1., DT),
            (0.5, 1., -1., 0.001),
        ] {
            spec["mass"] = J::Num(1.5 + fuel);
            spec["commands"] = arr([(0., start), (span, end)]
                .map(|(t, q)| obj([("t", J::Num(t)), ("throttle", J::Num(q))])));
            let track = solve(&spec, 60., 1.)?;
            let mut speed = 6. * (fuel / 1.5).ln_1p();
            if start * end < 0. {
                // Smoothstep from +1 to -1 burns 5/16 kg per second of span before zero.
                speed -= 12. * ((fuel - span * 5. / 16.) / 1.5).ln_1p();
            }
            assert!((track.report["final_speed_m_s"].f()? - speed.abs()).abs() < 1e-8);
        }
        Ok(())
    }

    #[test]
    fn two_fuel_pulses_inside_one_tick_are_both_integrated() -> R<()> {
        let spec = parse(
            br#"{"mass":2,"dry_mass":1.5,"burn_rate":1,"max_thrust_n":6,
            "commands":[{"t":0,"throttle":0},{"t":0.0005,"throttle":1},
                {"t":0.001,"throttle":0},{"t":0.002,"throttle":-1},{"t":0.003,"throttle":0}]}"#,
        )?;
        let track = solve(&spec, 60., DT)?;
        let speed = 6. * ((2. / 1.9995f64).ln() - (1.9995 / 1.9985f64).ln());
        assert!((track.report["final_speed_m_s"].f()? - speed.abs()).abs() < 1e-8);
        Ok(())
    }

    #[test]
    fn free_6dof_omnidirectional_torque_and_gyro_conservation() -> R<()> {
        let spec = parse(
            br#"{
            "kind": "free_6dof",
            "duration_s": 4.0,
            "mass": 100.0,
            "inertia": [20.0, 50.0, 35.0],
            "omega_deg_s": [18.0, 32.0, -14.0],
            "commands": [
                {"t": 0.0, "force_local": [500.0, -250.0, 120.0]},
                {"t": 4.0, "force_local": [500.0, -250.0, 120.0]}
            ]
        }"#,
        )?;
        let cfg = build_config(&spec, 4.0)?;
        let l0 = cfg.initial.q.rot(V(
            cfg.inertia.0 * cfg.initial.omega.0,
            cfg.inertia.1 * cfg.initial.omega.1,
            cfg.inertia.2 * cfg.initial.omega.2,
        ));
        let traj = solve(&spec, 24.0, 4.0)?;
        assert!(traj.report["final_speed_m_s"].f()? > 10.0);
        // Check angular momentum magnitude & world direction stay conserved under zero external torque.
        let mut st = cfg.initial;
        let steps = (cfg.duration_s / DT).ceil() as usize;
        for step in 0..steps {
            let t = step as f64 * DT;
            let (k1, _, _) = eval_derivs(&cfg, st, t);
            st = advance(&cfg, st, t, DT, k1);
        }
        let l1 = st.q.rot(V(
            cfg.inertia.0 * st.omega.0,
            cfg.inertia.1 * st.omega.1,
            cfg.inertia.2 * st.omega.2,
        ));
        let rel_err = (l1 - l0).len() / l0.len();
        assert!(rel_err < 1e-4, "angular momentum drift {rel_err}");
        Ok(())
    }
}
