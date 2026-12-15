//! In-memory f64 6-DOF flight / orbit integrator: variable-mass burns, point-mass gravity, drag, PD attitude with RCS limits, and 2-stage (3-DOF coarse, then 6-DOF fine) target shooting.
//! Body frame: `forward_axis` (default +Y) is the nose and thrust axis; body rates `w` are in the body frame and `q` rotates body to world (`q_dot = 1/2 q (w, 0)`).
use crate::dynamics::{Convergence, attitude, body_passes, closest_on_segment, finite, short};
use crate::json::{J, arr, obj};
use crate::math::{M, Q, Tr, V};
use crate::{R, fail};

const G0: f64 = 9.80665;

#[derive(Clone, Debug)]
pub struct BurnWindow {
    pub t_start: f64,
    pub t_end: f64,
    /// 0..=1 fraction of `FlightTrajectorySpec::thrust`.
    pub throttle: f64,
}

/// Point-mass attractor (central body / n-body source), `mu = G*M` in m^3/s^2.
#[derive(Clone, Debug)]
pub struct Attractor {
    pub pos: V,
    pub mu: f64,
    pub radius: f64,
}

#[derive(Clone, Debug)]
pub enum FlightTarget {
    None,
    /// World position the trajectory must pass through (closest approach).
    Position(V),
    /// Periapsis altitude above `bodies[body].radius`.
    Periapsis {
        body: usize,
        altitude: f64,
    },
}

#[derive(Clone, Debug)]
pub struct FlightTrajectorySpec {
    /// Actor time at which the solve starts; sample times count from it.
    pub t0: f64,
    pub dt: f64,
    pub duration: f64,
    pub pos0: V,
    pub vel0: V,
    /// Body-frame nose / thrust axis (unit).
    pub nose: V,
    /// Initial attitude (body to world) before the nose is turned onto `launch_dir`; it fixes the roll.
    pub attitude: Q,
    /// Initial nose / thrust axis (world, unit); the shooter adjusts its pitch toward the target.
    pub launch_dir: V,
    pub dry_mass: f64,
    pub fuel_mass: f64,
    /// Full-throttle thrust in N.
    pub thrust: f64,
    /// Specific impulse in s (`dm/dt = -thrust / (isp * g0)`).
    pub isp: f64,
    pub burns: Vec<BurnWindow>,
    pub bodies: Vec<Attractor>,
    pub uniform_gravity: V,
    /// Quadratic drag: `a = -drag_k * rho * |v| v / m`.
    pub drag_k: f64,
    pub air_density: f64,
    pub angular_damping: f64,
    /// Principal moments of inertia (body frame).
    pub inertia: V,
    pub rcs_torque: f64,
    pub kp: f64,
    pub kd: f64,
    pub target: FlightTarget,
    /// `target.tolerance_m`: how far the solved track may miss the target; None = [`target_tolerance`]'s 1% rule.
    pub target_tolerance_m: Option<f64>,
    /// Coarse-shot evaluation budget, >= 1 (checked by [`solve_flight_trajectory`]).
    pub max_shoot_iters: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct FlightSample {
    pub t: f64,
    pub pos: V,
    pub vel: V,
    pub rot: Q,
    pub mass: f64,
    /// 0..=1 current throttle.
    pub thrust: f64,
    /// +X,-X,+Y,-Y,+Z,-Z body-axis RCS firing weights, 0..=1.
    pub rcs_thruster_weights: [f64; 6],
}

/// Stage-1 outcome: `miss_m` is the point-mass model's miss, not the solved track's.
#[derive(Clone, Copy, Debug, Default)]
pub struct ShootReport {
    pub iterations: usize,
    pub miss_m: f64,
    pub pitch_rad: f64,
    pub dv_scale: f64,
}

#[derive(Clone, Debug)]
pub struct InMemoryFlightTrack {
    /// The solved spec; `spec.t0` is the actor time of `samples[0]`.
    pub spec: FlightTrajectorySpec,
    pub samples: Vec<FlightSample>,
    /// Stage 1 (point-mass coarse shot) only; `report` judges the solved track itself.
    pub shoot: ShootReport,
}

impl InMemoryFlightTrack {
    /// The solved track against `target`: its miss measured on `samples` (closest approach for a
    /// position, osculating periapsis at the end for a periapsis), within [`target_tolerance`].
    pub(crate) fn target(&self) -> Option<Convergence> {
        let s = &self.spec;
        let error = match &s.target {
            FlightTarget::None => return None,
            FlightTarget::Position(tgt) => self
                .samples
                .windows(2)
                .map(|w| closest_on_segment(w[0].pos, w[1].pos, *tgt).0)
                .fold(f64::INFINITY, f64::min),
            FlightTarget::Periapsis { body, altitude } => {
                let end = self.samples[self.samples.len() - 1];
                (periapsis_altitude(&s.bodies[*body], end.pos, end.vel) - altitude).abs()
            }
        };
        Some(Convergence {
            error,
            tolerance: target_tolerance(s),
        })
    }

    /// `flight_6dof_report` row (`shoot_converged`, `target_miss_m`, ..., `bodies[]`, `attitude`) and its
    /// result warnings; `what` names the actor's block.
    pub(crate) fn report(&self, what: &str) -> (J, Vec<String>) {
        let s = &self.spec;
        let bodies: Vec<(V, f64)> = s.bodies.iter().map(|b| (b.pos, b.radius)).collect();
        let passes = body_passes(self.samples.iter().map(|x| (x.t, x.pos)), &bodies);
        let mut row = obj([
            (
                "bodies",
                arr(passes.iter().enumerate().map(|(i, p)| p.to_json(i, s.t0))),
            ),
            (
                "attitude",
                attitude(self.samples.iter().map(|x| (s.t0 + x.t, x.rot))),
            ),
        ]);
        let mut warnings = vec![];
        if let Some(c) = self.target() {
            let coarse = short(self.shoot.miss_m);
            let fix = if self.shoot.miss_m > c.tolerance {
                format!(
                    "the coarse shot missed by {coarse} m after {} evaluations: it varies only the launch_dir pitch and a 0.05..2x throttle scale of the burns, which cannot reach the target; change launch_dir, velocity, burns or thrust_n, or raise max_shoot_iters",
                    self.shoot.iterations
                )
            } else if s.rcs_torque > 0. {
                format!(
                    "the coarse shot (ideal attitude) hit within {coarse} m, but rcs_torque_nm {} turns the nose too slowly to follow it; raise rcs_torque_nm (0 = ideal attitude) or lower inertia",
                    short(s.rcs_torque)
                )
            } else {
                format!(
                    "the coarse shot (step {} s) hit within {coarse} m, but the dt_s track drifted from it; the target is that sensitive to the step, so set dt_s to the coarse step",
                    short(coarse_step(s))
                )
            };
            row["shoot_converged"] = J::Bool(c.converged());
            row["target_miss_m"] = finite(c.error);
            row["target_tolerance_m"] = J::Num(c.tolerance);
            row["shoot_iterations"] = crate::json::num(self.shoot.iterations);
            row["coarse_miss_m"] = finite(self.shoot.miss_m);
            warnings.extend(c.warning(what, "m", &fix));
        }
        let excess = burn_excess(s);
        if excess > 0. {
            row["burn_excess_throttle_s"] = J::Num(excess);
        }
        let aim = aims_into(s);
        for (i, p) in passes.iter().enumerate() {
            if aim != Some(i) {
                warnings.extend(p.warning(what, i, s.t0));
            }
        }
        (row, warnings)
    }

    /// O(log N) interpolated state at actor time `t`. Hold the endpoint pose outside
    /// the solve, but do not fire the main engine or RCS during that hold.
    pub fn sample(&self, t: f64) -> FlightSample {
        let s = &self.samples;
        if t < self.spec.t0 || t >= self.spec.t0 + self.spec.duration {
            return FlightSample {
                thrust: 0.,
                rcs_thruster_weights: [0.; 6],
                ..s[if t < self.spec.t0 { 0 } else { s.len() - 1 }]
            };
        }
        let t = t - self.spec.t0;
        let i = s.partition_point(|x| x.t <= t);
        if i == 0 {
            return s[0];
        }
        if i == s.len() {
            return s[i - 1];
        }
        let (a, b) = (s[i - 1], s[i]);
        let u = ((t - a.t) / (b.t - a.t).max(1e-15)).clamp(0., 1.);
        let l = |x: f64, y: f64| x + (y - x) * u;
        let mut w = [0.; 6];
        for (k, wk) in w.iter_mut().enumerate() {
            *wk = l(a.rcs_thruster_weights[k], b.rcs_thruster_weights[k]);
        }
        FlightSample {
            t: l(a.t, b.t),
            pos: a.pos.lerp(b.pos, u),
            vel: a.vel.lerp(b.vel, u),
            rot: a.rot.slerp(b.rot, u),
            mass: l(a.mass, b.mass),
            thrust: l(a.thrust, b.thrust),
            rcs_thruster_weights: w,
        }
    }
    /// Rigid world transform at `t` (rotation from `rot`, translation `pos`).
    pub fn transform_at(&self, t: f64) -> M {
        let s = self.sample(t);
        Tr {
            t: s.pos,
            q: s.rot,
            s: V(1., 1., 1.),
        }
        .mat()
    }
}

fn v3(j: &J, k: &str, d: [f64; 3]) -> R<V> {
    let a = if j[k] == J::Null {
        d
    } else {
        j[k].numbers::<3>()?
    };
    if a.iter().any(|x| !x.is_finite()) {
        return fail(&format!("flight_6dof {k} must be finite"));
    }
    Ok(V::from(a))
}

fn num(j: &J, k: &str, d: f64, min: f64) -> R<f64> {
    let x = j[k].opt_f(d)?;
    if !x.is_finite() || x < min {
        return fail(&format!("flight_6dof {k} must be finite and >= {min}"));
    }
    Ok(x)
}

/// Parses the declarative `flight_6dof` JSON block (boundary validation lives here).
pub fn parse_flight_spec(j: &J) -> R<FlightTrajectorySpec> {
    let t0 = num(j, "t0", 0., 0.)?;
    let dt = num(j, "dt_s", 0.01, 0.)?;
    let duration = j["duration_s"].f()?;
    if dt <= 0. || !duration.is_finite() || duration <= 0. {
        return fail("flight_6dof needs dt_s > 0 and duration_s > 0");
    }
    let dry_mass = j["dry_mass_kg"].f()?;
    if !dry_mass.is_finite() || dry_mass <= 0. {
        return fail("flight_6dof dry_mass_kg must be positive");
    }
    let thrust = num(j, "thrust_n", 0., 0.)?;
    let isp = num(j, "isp_s", 300., 0.)?;
    if thrust > 0. && isp <= 0. {
        return fail("flight_6dof isp_s must be > 0 when thrust_n > 0");
    }
    let nose = crate::dynamics::solver6dof::forward_axis(j["forward_axis"].s().unwrap_or("+y"))?;
    let attitude = Q::from_euler_zyx_deg(v3(j, "rot_deg", [0.; 3])?);
    let launch = v3(j, "launch_dir", attitude.rot(nose).a())?;
    if launch.len() < 1e-9 {
        return fail("flight_6dof launch_dir must be non-zero");
    }
    let burns = if j["burns"] == J::Null {
        if thrust > 0. {
            vec![BurnWindow {
                t_start: 0.,
                t_end: duration,
                throttle: 1.,
            }]
        } else {
            vec![]
        }
    } else {
        let mut v = vec![];
        for b in j["burns"].items()? {
            let (t_start, t_end, throttle) =
                (b["start_s"].f()?, b["end_s"].f()?, b["throttle"].opt_f(1.)?);
            if !(t_start.is_finite()
                && t_end.is_finite()
                && t_end > t_start
                && (0. ..=1.).contains(&throttle))
            {
                return fail("flight_6dof burn needs end_s > start_s and throttle in [0,1]");
            }
            v.push(BurnWindow {
                t_start,
                t_end,
                throttle,
            });
        }
        v
    };
    let fuel_mass = num(j, "fuel_mass_kg", 0., 0.)?;
    if thrust > 0. && fuel_mass <= 0. {
        let burn_s: f64 = burns
            .iter()
            .map(|b| b.throttle * (b.t_end.min(duration) - b.t_start.max(0.)).max(0.))
            .sum();
        return fail(&format!(
            "flight_6dof thrust_n > 0 burns propellant but fuel_mass_kg is 0, so the engine never fires; the burns need {:.6} kg (thrust_n * burn seconds / (isp_s * 9.80665)). Set fuel_mass_kg, or omit thrust_n for an unpowered flight",
            thrust * burn_s / (isp * G0)
        ));
    }
    let mut bodies = vec![];
    if j["bodies"] != J::Null {
        for b in j["bodies"].items()? {
            let (mu, radius) = (num(b, "mu", 0., 0.)?, num(b, "radius_m", 0., 0.)?);
            if mu <= 0. {
                return fail("flight_6dof body mu must be > 0");
            }
            bodies.push(Attractor {
                pos: v3(b, "position", [0.; 3])?,
                mu,
                radius,
            });
        }
    }
    let inertia = v3(j, "inertia", [1.; 3])?;
    if inertia.0 <= 0. || inertia.1 <= 0. || inertia.2 <= 0. {
        return fail("flight_6dof inertia components must be positive");
    }
    let iters = &j["max_shoot_iters"];
    let max_shoot_iters = iters.opt_u(64).map_err(|_| {
        format!(
            "flight_6dof max_shoot_iters must be an integer >= 1, got {}",
            iters.got()
        )
    })?;
    let tj = &j["target"];
    let target_tolerance_m = match &tj["tolerance_m"] {
        J::Null => None,
        t => match t.f()? {
            t if t > 0. => Some(t),
            t => {
                return fail(&format!(
                    "flight_6dof target.tolerance_m must be > 0, got {t}"
                ));
            }
        },
    };
    let target = if j["target"] == J::Null {
        FlightTarget::None
    } else if tj["position"] != J::Null {
        FlightTarget::Position(v3(tj, "position", [0.; 3])?)
    } else if tj["periapsis_altitude_m"] != J::Null {
        let body = num(tj, "body", 0., 0.)? as usize;
        if body >= bodies.len() {
            return fail("flight_6dof periapsis target body index out of range");
        }
        FlightTarget::Periapsis {
            body,
            altitude: num(tj, "periapsis_altitude_m", 0., f64::MIN)?,
        }
    } else {
        return fail("flight_6dof target needs position or periapsis_altitude_m");
    };
    Ok(FlightTrajectorySpec {
        t0,
        dt,
        duration,
        pos0: v3(j, "position", [0.; 3])?,
        vel0: v3(j, "velocity", [0.; 3])?,
        nose,
        attitude,
        launch_dir: launch.unit(),
        dry_mass,
        fuel_mass,
        thrust,
        isp,
        burns,
        bodies,
        uniform_gravity: v3(j, "gravity", [0.; 3])?,
        drag_k: num(j, "drag_k", 0., 0.)?,
        air_density: num(j, "air_density", 0., 0.)?,
        angular_damping: num(j, "angular_damping", 0., 0.)?,
        inertia,
        rcs_torque: num(j, "rcs_torque_nm", 0., 0.)?,
        kp: num(j, "kp", 4., 0.)?,
        kd: num(j, "kd", 3., 0.)?,
        target,
        target_tolerance_m,
        max_shoot_iters,
    })
}

/// Fraction of `[t0, t1]` covered by burn windows, weighted by throttle; overlapping windows add
/// up to at most full throttle (what they ask for past it is reported by [`burn_excess`]).
fn burn_frac(s: &FlightTrajectorySpec, t0: f64, t1: f64) -> f64 {
    let h = t1 - t0;
    s.burns
        .iter()
        .map(|b| b.throttle * (t1.min(b.t_end) - t0.max(b.t_start)).max(0.) / h)
        .sum::<f64>()
        .min(1.)
}

/// Throttle-seconds the burn plan asks for past full throttle over `[0, duration]`, where windows
/// overlap: the integral of max(0, summed throttle - 1). The engine gives at most full throttle.
fn burn_excess(s: &FlightTrajectorySpec) -> f64 {
    let mut edges: Vec<f64> = s
        .burns
        .iter()
        .flat_map(|b| [b.t_start, b.t_end])
        .map(|t| t.max(0.).min(s.duration))
        .collect();
    edges.sort_by(f64::total_cmp);
    edges
        .windows(2)
        .map(|w| {
            let mid = 0.5 * (w[0] + w[1]);
            let sum: f64 = s
                .burns
                .iter()
                .filter(|b| b.t_start <= mid && mid < b.t_end)
                .map(|b| b.throttle)
                .sum();
            (sum - 1.).max(0.) * (w[1] - w[0])
        })
        .sum()
}

/// (thrust N, mass flow kg/s) held constant over `[t0, t0+h]`, limited by the remaining fuel.
fn step_burn(s: &FlightTrajectorySpec, t0: f64, h: f64, scale: f64, mass: f64) -> (f64, f64) {
    let fuel = mass - s.dry_mass;
    if s.thrust <= 0. || fuel <= 1e-12 {
        return (0., 0.);
    }
    let mut f = s.thrust * burn_frac(s, t0, t0 + h) * scale;
    let mut md = f / (s.isp * G0);
    if md * h > fuel {
        let k = fuel / (md * h);
        f *= k;
        md *= k;
    }
    (f, md)
}

fn accel(s: &FlightTrajectorySpec, p: V, v: V, m: f64, force: V) -> V {
    let mut a = s.uniform_gravity + force * (1. / m);
    for b in &s.bodies {
        let r = b.pos - p;
        let d2 = r.dot(r).max(1e-9);
        a = a + r * (b.mu / (d2 * d2.sqrt()));
    }
    if s.drag_k > 0. && s.air_density > 0. {
        a = a - v * (s.drag_k * s.air_density * v.len() / m);
    }
    a
}

/// Stage-1 point-mass RK4 with thrust along a fixed `dir`; calls `obs(prev_pos, pos)` per step.
fn sim1(
    s: &FlightTrajectorySpec,
    dir: V,
    scale: f64,
    hs: f64,
    mut obs: impl FnMut(V, V),
) -> (V, V) {
    let n = ((s.duration / hs).ceil() as usize).max(1);
    let h = s.duration / n as f64;
    let (mut p, mut v, mut m) = (s.pos0, s.vel0, s.dry_mass + s.fuel_mass);
    for i in 0..n {
        let (f, md) = step_burn(s, i as f64 * h, h, scale, m);
        let thr = dir * f;
        let a = |p: V, v: V, tau: f64| accel(s, p, v, m - md * tau, thr);
        let (k1v, k1a) = (v, a(p, v, 0.));
        let (k2v, k2a) = (
            v + k1a * (h / 2.),
            a(p + k1v * (h / 2.), v + k1a * (h / 2.), h / 2.),
        );
        let (k3v, k3a) = (
            v + k2a * (h / 2.),
            a(p + k2v * (h / 2.), v + k2a * (h / 2.), h / 2.),
        );
        let (k4v, k4a) = (v + k3a * h, a(p + k3v * h, v + k3a * h, h));
        let np = p + (k1v + k2v * 2. + k3v * 2. + k4v) * (h / 6.);
        v = v + (k1a + k2a * 2. + k3a * 2. + k4a) * (h / 6.);
        obs(p, np);
        p = np;
        m -= md * h;
    }
    (p, v)
}

/// Pitch rotation axis `k` (perpendicular to launch), unit aim direction `u`, and in-plane "up" axis `w`.
fn basis(s: &FlightTrajectorySpec) -> (V, V, V) {
    let l = s.launch_dir.unit();
    let aim = match &s.target {
        FlightTarget::Position(t) => (*t - s.pos0).unit(),
        FlightTarget::Periapsis { body, .. } => (s.bodies[*body].pos - s.pos0).unit(),
        FlightTarget::None => V::Y,
    };
    let c = l.cross(aim);
    let k = if c.len() < 1e-9 { l.perp() } else { c.unit() };
    let mut w = k.cross(aim).unit();
    if w.dot(l) < 0. {
        w = -w;
    }
    (k, aim, w)
}

/// `launch_dir` rotated by `p` about `k` (k is perpendicular to launch_dir).
fn pitched(s: &FlightTrajectorySpec, k: V, p: f64) -> V {
    let l = s.launch_dir.unit();
    l * p.cos() + k.cross(l) * p.sin()
}

struct Shoot<'a> {
    s: &'a FlightTrajectorySpec,
    hs: f64,
    cap: usize,
    evals: usize,
    tol: f64,
    k: V,
    u: V,
    w: V,
    /// (miss, pitch, scale) of the best evaluation so far.
    best: (f64, f64, f64),
}

impl Shoot<'_> {
    /// Returns (signed residual, miss) for pitch `p` and throttle scale `sc`.
    fn eval(&mut self, p: f64, sc: f64) -> (f64, f64) {
        self.evals += 1;
        let sp = self.s;
        let dir = pitched(sp, self.k, p);
        let (g, miss) = match &sp.target {
            FlightTarget::Position(tgt) => {
                let (tgt, u, w) = (*tgt, self.u, self.w);
                let (mut best, mut cross) = (f64::MAX, None::<V>);
                sim1(sp, dir, sc, self.hs, |a, b| {
                    best = best.min(closest_on_segment(a, b, tgt).0);
                    let (da, db) = ((a - tgt).dot(u), (b - tgt).dot(u));
                    if cross.is_none() && da < 0. && db >= 0. {
                        cross = Some(a.lerp(b, -da / (db - da)));
                    }
                });
                (cross.map_or(-best, |pc| (pc - tgt).dot(w)), best)
            }
            FlightTarget::Periapsis { body, altitude } => {
                let (pe, ve) = sim1(sp, dir, sc, self.hs, |_, _| {});
                let g = periapsis_altitude(&sp.bodies[*body], pe, ve) - altitude;
                (g, g.abs())
            }
            FlightTarget::None => (0., 0.),
        };
        if miss < self.best.0 {
            self.best = (miss, p, sc);
        }
        (g, miss)
    }

    fn done(&self) -> bool {
        self.evals >= self.cap || self.best.0 < self.tol
    }

    /// Scan for a sign change over `[lo, hi]`, then damped secant inside the bracket (bisection when a step stalls).
    fn solve_axis(&mut self, pitch: bool, lo: f64, hi: f64, other: f64) {
        let ev = |me: &mut Self, x: f64| {
            if pitch {
                me.eval(x, other).0
            } else {
                me.eval(other, x).0
            }
        };
        let n = 16;
        let mut prev: Option<(f64, f64)> = None;
        let mut bracket = None;
        for i in 0..=n {
            if self.done() {
                return;
            }
            let x = lo + (hi - lo) * i as f64 / n as f64;
            let g = ev(self, x);
            if let Some((px, pg)) = prev
                && (pg < 0.) != (g < 0.)
            {
                bracket = Some(((px, pg), (x, g)));
                break;
            }
            prev = Some((x, g));
        }
        let Some(((mut a, mut ga), (mut b, mut gb))) = bracket else {
            return;
        };
        let (mut bis, mut last) = (false, ga.abs().min(gb.abs()));
        while !self.done() && (b - a).abs() > 1e-12 {
            let w = (b - a).abs();
            let x = if bis || gb == ga {
                0.5 * (a + b)
            } else {
                (a - ga * (b - a) / (gb - ga)).clamp(a.min(b) + 0.05 * w, a.max(b) - 0.05 * w)
            };
            let g = ev(self, x);
            if (g < 0.) == (ga < 0.) {
                (a, ga) = (x, g);
            } else {
                (b, gb) = (x, g);
            }
            bis = g.abs() > 0.5 * last;
            last = last.min(g.abs());
        }
    }
}

/// Osculating periapsis altitude above `b` of the state `(p, v)`.
fn periapsis_altitude(b: &Attractor, p: V, v: V) -> f64 {
    let r = p - b.pos;
    let h = r.cross(v);
    let e = v.cross(h) * (1. / b.mu) - r * (1. / r.len().max(1e-9));
    h.dot(h) / (b.mu * (1. + e.len())) - b.radius
}

/// Stage-1 integration step (s).
fn coarse_step(s: &FlightTrajectorySpec) -> f64 {
    s.dt.max(s.duration / 2000.)
}

/// Stage-1 stop tolerance (m), its numeric resolution: 1e-4 (position) or 1e-6 (periapsis) of
/// the problem length, plus 1 mm.
fn stop_tolerance(s: &FlightTrajectorySpec) -> f64 {
    match &s.target {
        FlightTarget::None => 0.,
        FlightTarget::Position(t) => 1e-4 * (*t - s.pos0).len() + 1e-3,
        FlightTarget::Periapsis { body, .. } => {
            1e-6 * (s.pos0.len() + s.bodies[*body].radius) + 1e-3
        }
    }
}

/// How far the solved track may miss its target (m): `target_tolerance_m` when given, else 1% of
/// the length the target sets (the start-to-point distance, or the periapsis altitude), the
/// accuracy the shooter is held to (its tests: a 4 km lob within 40 m, a 50 km periapsis within
/// 500 m), never below the stop tolerance.
pub(crate) fn target_tolerance(s: &FlightTrajectorySpec) -> f64 {
    if let Some(t) = s.target_tolerance_m {
        return t;
    }
    let len = match &s.target {
        FlightTarget::None => 0.,
        FlightTarget::Position(t) => (*t - s.pos0).len(),
        FlightTarget::Periapsis { altitude, .. } => altitude.abs(),
    };
    (0.01 * len).max(stop_tolerance(s))
}

/// The body whose surface the target lies at or below: reaching that surface is the aim, not a crash.
fn aims_into(s: &FlightTrajectorySpec) -> Option<usize> {
    match &s.target {
        FlightTarget::None => None,
        FlightTarget::Periapsis { body, altitude } => (*altitude <= 0.).then_some(*body),
        FlightTarget::Position(p) => {
            let tol = target_tolerance(s);
            s.bodies
                .iter()
                .position(|b| (*p - b.pos).len() <= b.radius + tol)
        }
    }
}

/// Stage 1: coarse 3-DOF shooting. Position targets solve pitch then throttle scale; periapsis targets solve scale then pitch.
fn shoot(s: &FlightTrajectorySpec) -> ShootReport {
    if matches!(s.target, FlightTarget::None) {
        return ShootReport {
            iterations: 0,
            miss_m: 0.,
            pitch_rad: 0.,
            dv_scale: 1.,
        };
    }
    let (k, u, w) = basis(s);
    let mut sh = Shoot {
        s,
        hs: coarse_step(s),
        cap: s.max_shoot_iters,
        evals: 0,
        // a tolerance_m tighter than the numeric stop keeps shooting to it (the default never is)
        tol: stop_tolerance(s).min(target_tolerance(s)),
        k,
        u,
        w,
        best: (f64::INFINITY, 0., 1.),
    };
    let order = if matches!(s.target, FlightTarget::Position(_)) {
        [true, false]
    } else {
        [false, true]
    };
    for pitch in order {
        if sh.done() {
            break;
        }
        let (_, p, sc) = sh.best;
        let (p, sc) = if sh.evals == 0 { (0., 1.) } else { (p, sc) };
        if pitch {
            sh.solve_axis(true, -std::f64::consts::PI, std::f64::consts::PI, sc);
        } else {
            sh.solve_axis(false, 0.05, 2., p);
        }
    }
    ShootReport {
        iterations: sh.evals,
        miss_m: sh.best.0,
        pitch_rad: sh.best.1,
        dv_scale: sh.best.2,
    }
}

#[derive(Clone, Copy)]
struct S2 {
    p: V,
    v: V,
    q: Q,
    w: V,
    m: f64,
}

#[derive(Clone, Copy)]
struct D2 {
    dp: V,
    dv: V,
    dq: Q,
    dw: V,
    dm: f64,
}

/// PD attitude torque in the body frame, clamped per axis to `rcs_torque` (only called when it is > 0).
fn torque(sp: &FlightTrajectorySpec, q: Q, w: V, cmd: V) -> V {
    let nose = q.rot(sp.nose);
    let ew = if nose.dot(cmd) < -0.999_999 {
        nose.perp()
    } else {
        nose.cross(cmd)
    };
    let e = q.inv().rot(ew);
    let (i, c) = (sp.inertia, sp.rcs_torque);
    let ax = |ii: f64, e: f64, w: f64| {
        (ii * (sp.kp * e - sp.kd * w) - sp.angular_damping * w).clamp(-c, c)
    };
    V(ax(i.0, e.0, w.0), ax(i.1, e.1, w.1), ax(i.2, e.2, w.2))
}

fn deriv(sp: &FlightTrajectorySpec, s: &S2, f: f64, md: f64, cmd: V) -> D2 {
    let ideal = sp.rcs_torque <= 0.;
    let nose = if ideal { cmd } else { s.q.rot(sp.nose) };
    let dv = accel(sp, s.p, s.v, s.m, nose * f);
    if ideal {
        return D2 {
            dp: s.v,
            dv,
            dq: Q(V::default(), 0.),
            dw: V::default(),
            dm: -md,
        };
    }
    let (tq, i, w) = (torque(sp, s.q, s.w, cmd), sp.inertia, s.w);
    let dw = V(
        (tq.0 - (i.2 - i.1) * w.1 * w.2) / i.0,
        (tq.1 - (i.0 - i.2) * w.2 * w.0) / i.1,
        (tq.2 - (i.1 - i.0) * w.0 * w.1) / i.2,
    );
    let wq = s.q * Q(w, 0.);
    D2 {
        dp: s.v,
        dv,
        dq: Q(wq.0 * 0.5, wq.1 * 0.5),
        dw,
        dm: -md,
    }
}

fn axpy(s: &S2, d: &D2, h: f64) -> S2 {
    S2 {
        p: s.p + d.dp * h,
        v: s.v + d.dv * h,
        q: Q(s.q.0 + d.dq.0 * h, s.q.1 + d.dq.1 * h).unit(),
        w: s.w + d.dw * h,
        m: s.m + d.dm * h,
    }
}

fn comb(a: &D2, b: &D2, c: &D2, d: &D2) -> D2 {
    let f = |x: V, y: V, z: V, w: V| (x + y * 2. + z * 2. + w) * (1. / 6.);
    D2 {
        dp: f(a.dp, b.dp, c.dp, d.dp),
        dv: f(a.dv, b.dv, c.dv, d.dv),
        dq: Q(
            f(a.dq.0, b.dq.0, c.dq.0, d.dq.0),
            (a.dq.1 + 2. * b.dq.1 + 2. * c.dq.1 + d.dq.1) / 6.,
        ),
        dw: f(a.dw, b.dw, c.dw, d.dw),
        dm: a.dm,
    }
}

fn rcs_weights(sp: &FlightTrajectorySpec, s: &S2, cmd: V) -> [f64; 6] {
    if sp.rcs_torque <= 0. {
        return [0.; 6];
    }
    let tq = torque(sp, s.q, s.w, cmd);
    let r = |x: f64| (x / sp.rcs_torque).clamp(-1., 1.);
    let (x, y, z) = (r(tq.0), r(tq.1), r(tq.2));
    [
        x.max(0.),
        (-x).max(0.),
        y.max(0.),
        (-y).max(0.),
        z.max(0.),
        (-z).max(0.),
    ]
}

struct AnimationBake {
    track: InMemoryFlightTrack,
    // Before the final step, which may span only a fraction of dt.
    checkpoint: S2,
}

pub fn solve_flight_trajectory(spec: &FlightTrajectorySpec) -> Result<InMemoryFlightTrack, String> {
    if !(spec.dt > 0. && spec.dt.is_finite() && spec.duration > 0. && spec.duration.is_finite()) {
        return Err("flight_6dof needs finite dt > 0 and duration > 0".into());
    }
    if spec.max_shoot_iters == 0 {
        return Err("flight_6dof max_shoot_iters must be an integer >= 1, got 0".into());
    }
    let n = (spec.duration / spec.dt).ceil();
    crate::dynamics::check_track_size(
        "flight_6dof",
        n + 1.,
        std::mem::size_of::<FlightSample>(),
        "raise dt_s or shorten duration_s",
    )
    .map_err(|e| e.to_string())?;
    if let FlightTarget::Periapsis { body, .. } = spec.target
        && body >= spec.bodies.len()
    {
        return Err("flight_6dof periapsis target body index out of range".into());
    }
    let n = (n as usize).max(1);
    let limit = crate::system::cache_budget().shared;
    // Only free animation can extend its duration without globally re-solving.
    if limit == 0
        || !matches!(spec.target, FlightTarget::None)
        || (n + 1).saturating_mul(size_of::<FlightSample>()) > limit
    {
        return animate(spec, n, None).map(|b| b.track);
    }
    static CACHE: crate::bake_cache::BakeCache<(String, u64), AnimationBake> =
        crate::bake_cache::BakeCache::new();
    let key = (
        format!(
            "{:?}",
            FlightTrajectorySpec {
                duration: 0.,
                ..spec.clone()
            }
        ),
        spec.duration.to_bits(),
    );
    let (bake, hit) = CACHE
        .get_or_bake(
            key.clone(),
            limit,
            || {
                let old = CACHE.get_matching(|k, old| {
                    if k.0 == key.0 && old.track.spec.duration < spec.duration {
                        old.track.samples.len().saturating_sub(2)
                    } else {
                        0
                    }
                });
                animate(spec, n, old.as_deref()).map_err(Into::into)
            },
            |k, b| {
                k.0.capacity()
                    + b.track.samples.capacity() * size_of::<FlightSample>()
                    + b.track.spec.bodies.capacity() * size_of::<Attractor>()
                    + b.track.spec.burns.capacity() * size_of::<BurnWindow>()
            },
        )
        .map_err(|e| e.to_string())?;
    crate::system::cache_event(if hit { "flight_hit" } else { "flight_miss" });
    Ok(bake.track.clone())
}

fn animate(
    spec: &FlightTrajectorySpec,
    n: usize,
    old: Option<&AnimationBake>,
) -> Result<AnimationBake, String> {
    let shoot = shoot(spec);
    let cmd = pitched(spec, basis(spec).0, shoot.pitch_rad);
    let ideal = spec.rcs_torque <= 0.;
    let aim = if ideal { cmd } else { spec.launch_dir };
    let mut st = S2 {
        p: spec.pos0,
        v: spec.vel0,
        // Turn the nose of the initial attitude onto the aim by the shortest arc, keeping its roll.
        q: Q::arc(spec.attitude.rot(spec.nose), aim) * spec.attitude,
        w: V::default(),
        m: spec.dry_mass + spec.fuel_mass,
    };
    let mut samples = Vec::with_capacity(n + 1);
    let mut thr = 0.;
    if let Some(old) = old {
        crate::system::cache_event("flight_resume");
        samples.extend_from_slice(&old.track.samples[..old.track.samples.len() - 2]);
        st = old.checkpoint;
    }
    let mut checkpoint = st;
    for i in samples.len()..n {
        if i % 128 == 0 {
            crate::system::check_canceled().map_err(|e| e.to_string())?;
        }
        let t = i as f64 * spec.dt;
        let h = spec.dt.min(spec.duration - t);
        if h <= 0. {
            break;
        }
        checkpoint = st;
        let (f, md) = step_burn(spec, t, h, shoot.dv_scale, st.m);
        thr = if spec.thrust > 0. {
            (f / spec.thrust).min(1.)
        } else {
            0.
        };
        samples.push(FlightSample {
            t,
            pos: st.p,
            vel: st.v,
            rot: st.q,
            mass: st.m,
            thrust: thr,
            rcs_thruster_weights: rcs_weights(spec, &st, cmd),
        });
        let k1 = deriv(spec, &st, f, md, cmd);
        let k2 = deriv(spec, &axpy(&st, &k1, h / 2.), f, md, cmd);
        let k3 = deriv(spec, &axpy(&st, &k2, h / 2.), f, md, cmd);
        let k4 = deriv(spec, &axpy(&st, &k3, h), f, md, cmd);
        st = axpy(&st, &comb(&k1, &k2, &k3, &k4), h);
        st.m = st.m.max(spec.dry_mass);
    }
    samples.push(FlightSample {
        t: spec.duration,
        pos: st.p,
        vel: st.v,
        rot: st.q,
        mass: st.m,
        thrust: thr,
        rcs_thruster_weights: rcs_weights(spec, &st, cmd),
    });
    Ok(AnimationBake {
        checkpoint,
        track: InMemoryFlightTrack {
            spec: spec.clone(),
            samples,
            shoot,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> FlightTrajectorySpec {
        FlightTrajectorySpec {
            t0: 0.,
            dt: 0.01,
            duration: 2.,
            pos0: V::default(),
            vel0: V::default(),
            nose: V::Y,
            attitude: Q::default(),
            launch_dir: V::Y,
            dry_mass: 1.,
            fuel_mass: 0.,
            thrust: 0.,
            isp: 300.,
            burns: vec![],
            bodies: vec![],
            uniform_gravity: V::default(),
            drag_k: 0.,
            air_density: 0.,
            angular_damping: 0.,
            inertia: V(1., 1., 1.),
            rcs_torque: 0.,
            kp: 4.,
            kd: 3.,
            target: FlightTarget::None,
            target_tolerance_m: None,
            max_shoot_iters: 64,
        }
    }

    #[test]
    fn animation_continuation_replays_only_the_partial_boundary() {
        let mut spec = base();
        spec.duration = 1.025;
        spec.vel0 = V(1., 2., 3.);
        spec.uniform_gravity = V(0., -2., 0.);
        let old = animate(&spec, 103, None).unwrap();
        spec.duration = 2.75;
        let resumed = animate(&spec, 275, Some(&old)).unwrap();
        let fresh = animate(&spec, 275, None).unwrap();
        assert_eq!(
            format!("{:?}", resumed.track.samples),
            format!("{:?}", fresh.track.samples)
        );
        let first = solve_flight_trajectory(&spec).unwrap();
        spec.vel0 = V::Y;
        let changed = solve_flight_trajectory(&spec).unwrap();
        assert_ne!(
            first.samples.last().unwrap().pos.a(),
            changed.samples.last().unwrap().pos.a()
        );
    }

    fn lob() -> FlightTrajectorySpec {
        FlightTrajectorySpec {
            dt: 0.05,
            duration: 120.,
            dry_mass: 100.,
            fuel_mass: 50.,
            thrust: 3000.,
            burns: vec![BurnWindow {
                t_start: 0.,
                t_end: 20.,
                throttle: 1.,
            }],
            uniform_gravity: V(0., -9.81, 0.),
            target: FlightTarget::Position(V(4000., 0., 0.)),
            ..base()
        }
    }

    #[test]
    fn ballistic_matches_parabola() {
        let s = FlightTrajectorySpec {
            vel0: V(10., 20., 0.),
            uniform_gravity: V(0., -9.81, 0.),
            ..base()
        };
        let e = solve_flight_trajectory(&s).unwrap().samples.pop().unwrap();
        let (x, y) = (10. * 2., 20. * 2. - 0.5 * 9.81 * 4.);
        assert!((e.pos.0 - x).abs() / x < 1e-6 && (e.pos.1 - y).abs() / y < 1e-6);
    }

    #[test]
    fn rocket_mass_drop_is_exact() {
        let s = FlightTrajectorySpec {
            duration: 20.,
            dry_mass: 100.,
            fuel_mass: 50.,
            thrust: 1000.,
            isp: 250.,
            burns: vec![BurnWindow {
                t_start: 0.,
                t_end: 10.,
                throttle: 1.,
            }],
            ..base()
        };
        let tr = solve_flight_trajectory(&s).unwrap();
        let drop = 1000. * 10. / (250. * G0);
        assert!((tr.samples.last().unwrap().mass - (150. - drop)).abs() < 1e-6);
        let dry = FlightTrajectorySpec { fuel_mass: 1., ..s };
        let tr = solve_flight_trajectory(&dry).unwrap();
        assert!(tr.samples.iter().all(|x| x.mass >= 100. - 1e-12));
        assert!((tr.samples.last().unwrap().mass - 100.).abs() < 1e-9);
    }

    #[test]
    fn position_target_converges() {
        let tr = solve_flight_trajectory(&lob()).unwrap();
        assert!(tr.shoot.iterations <= 64);
        assert!(tr.shoot.miss_m < 40., "stage-1 miss {}", tr.shoot.miss_m);
        let d = tr
            .samples
            .iter()
            .map(|x| (x.pos - V(4000., 0., 0.)).len())
            .fold(f64::MAX, f64::min);
        assert!(d < 100., "stage-2 closest sample {d}");
        // the solved track itself is judged: within 1% of the 4 km distance, so no warning
        let (row, warnings) = tr.report("lob");
        assert_eq!(row["shoot_converged"], J::Bool(true));
        assert!((row["target_tolerance_m"].f().unwrap() - 40.).abs() < 1e-9);
        assert!(row["target_miss_m"].f().unwrap() <= 40.);
        assert!(row["shoot_iterations"].u().unwrap() <= 64);
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn unreachable_target_terminates_within_cap() {
        let s = FlightTrajectorySpec {
            target: FlightTarget::Position(V(1e7, 0., 0.)),
            max_shoot_iters: 20,
            ..lob()
        };
        let tr = solve_flight_trajectory(&s).unwrap();
        assert!(tr.shoot.iterations <= 20 && tr.shoot.miss_m > 1e5);
        let (row, warnings) = tr.report("lob");
        assert_eq!(row["shoot_converged"], J::Bool(false));
        assert!(row["target_miss_m"].f().unwrap() > 1e5);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings[0].starts_with("lob: missed its target by")
                && warnings[0].contains("launch_dir"),
            "{}",
            warnings[0]
        );
    }

    #[test]
    fn periapsis_target_converges() {
        let s = FlightTrajectorySpec {
            dt: 0.05,
            duration: 60.,
            pos0: V(7e6, 0., 0.),
            vel0: V(0., 0., 7000.),
            launch_dir: V(0., 0., 1.),
            dry_mass: 1000.,
            fuel_mass: 500.,
            thrust: 20000.,
            burns: vec![BurnWindow {
                t_start: 0.,
                t_end: 30.,
                throttle: 1.,
            }],
            bodies: vec![Attractor {
                pos: V::default(),
                mu: 3.986004418e14,
                radius: 6.371e6,
            }],
            target: FlightTarget::Periapsis {
                body: 0,
                altitude: 50_000.,
            },
            ..base()
        };
        let tr = solve_flight_trajectory(&s).unwrap();
        assert!(tr.shoot.iterations <= 64);
        assert!(tr.shoot.miss_m < 500., "periapsis miss {}", tr.shoot.miss_m);
        let (row, warnings) = tr.report("orbiter");
        assert_eq!(row["shoot_converged"], J::Bool(true));
        assert!((row["target_tolerance_m"].f().unwrap() - 500.).abs() < 1e-9);
        let earth = &row["bodies"].items().unwrap()[0];
        // a 60 s burn from 629 km altitude stays far above the surface
        assert!(earth["min_altitude_m"].f().unwrap() > 5e5);
        assert_eq!(earth["impact_t_s"], J::Null);
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn a_lagging_track_that_misses_and_enters_the_body_warns_twice() -> R<()> {
        // Lunar deorbit aimed at a 4 km periapsis. The coarse shot assumes ideal attitude; 50 N*m of
        // RCS turns the 5000 kg*m^2 ship too slowly, so the solved track ends up crossing the Moon.
        let s = spec(
            r#"{"duration_s": 4000, "dt_s": 0.1, "dry_mass_kg": 1000, "fuel_mass_kg": 400,
            "thrust_n": 400000, "rcs_torque_nm": 50, "inertia": [5000, 5000, 5000],
            "position": [1837400, 0, 0], "velocity": [0, 0, 1633.8], "launch_dir": [0, 0, -1],
            "bodies": [{"mu": 4.9048695e12, "radius_m": 1737400}],
            "burns": [{"start_s": 0, "end_s": 30}], "target": {"periapsis_altitude_m": 4000}}"#,
        )?;
        let tr = solve_flight_trajectory(&s)?;
        let (row, warnings) = tr.report("actor 'lander' flight_6dof");
        assert_eq!(row["shoot_converged"], J::Bool(false));
        assert!(row["target_miss_m"].f()? > 1e5, "{}", row.dump());
        let moon = &row["bodies"].items()?[0];
        assert!(moon["min_altitude_m"].f()? < 0., "{}", moon.dump());
        let impact = moon["impact_t_s"].f()?;
        assert!(impact > 0. && impact <= 4000., "{impact}");
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("rcs_torque_nm"), "{}", warnings[0]);
        assert!(
            warnings[1].contains("below the surface of body 0"),
            "{}",
            warnings[1]
        );
        Ok(())
    }

    #[test]
    fn entering_the_body_warns_unless_the_target_is_on_its_surface() {
        // Radial fall from rest at r = 20 onto a radius-10 body (mu 4000): r0^3/(2 mu) = 1 s, so the
        // surface (r/r0 = 1/2) is crossed at sqrt(1/4) + acos(sqrt(1/2)) = 1.285 s; the solve stops at r ~ 7.
        let fall = |target: V| FlightTrajectorySpec {
            duration: 1.4,
            pos0: V(0., 20., 0.),
            bodies: vec![Attractor {
                pos: V::default(),
                mu: 4000.,
                radius: 10.,
            }],
            target: FlightTarget::Position(target),
            ..base()
        };
        let landing = solve_flight_trajectory(&fall(V(0., 10., 0.))).unwrap();
        let (row, warnings) = landing.report("probe");
        assert_eq!(row["shoot_converged"], J::Bool(true));
        let impact = row["bodies"].items().unwrap()[0]["impact_t_s"].f().unwrap();
        assert!((impact - 1.285).abs() < 0.02, "impact at {impact} s");
        assert!(warnings.is_empty(), "the aim is the surface: {warnings:?}");
        let (_, warnings) = solve_flight_trajectory(&fall(V(0., 15., 0.)))
            .unwrap()
            .report("probe");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].starts_with("probe: the track goes below the surface of body 0"));
    }

    #[test]
    fn sampling_is_exact_and_interpolates() {
        let s = FlightTrajectorySpec {
            vel0: V(10., 20., 0.),
            uniform_gravity: V(0., -9.81, 0.),
            ..base()
        };
        let tr = solve_flight_trajectory(&s).unwrap();
        let (a, b) = (tr.samples[3], tr.samples[4]);
        let at = tr.sample(a.t);
        assert!((at.pos - a.pos).len() < 1e-9 && (at.mass - a.mass).abs() < 1e-12);
        let mid = tr.sample(0.5 * (a.t + b.t));
        assert!(mid.pos.0 > a.pos.0 && mid.pos.0 < b.pos.0);
        assert!((mid.rot.dot(mid.rot) - 1.).abs() < 1e-9);
        assert!((tr.sample(-5.).t - 0.).abs() < 1e-12 && (tr.sample(99.).t - 2.).abs() < 1e-12);
        assert!((tr.transform_at(a.t).1 - a.pos).len() < 1e-9);
    }

    #[test]
    fn attitude_tracks_command_with_limited_rcs() {
        let s = FlightTrajectorySpec {
            inertia: V(100., 100., 100.),
            rcs_torque: 50.,
            ..lob()
        };
        let tr = solve_flight_trajectory(&s).unwrap();
        let cmd = pitched(&s, basis(&s).0, tr.shoot.pitch_rad);
        let nose = tr.samples.last().unwrap().rot.rot(V::Y);
        assert!(nose.dot(cmd).clamp(-1., 1.).acos().to_degrees() < 2.);
        assert!(tr.samples.iter().all(|x| {
            x.rcs_thruster_weights
                .iter()
                .all(|w| (0. ..=1.).contains(w))
        }));
    }

    fn spec(json: &str) -> R<FlightTrajectorySpec> {
        parse_flight_spec(&crate::json::parse(json.as_bytes())?)
    }

    #[test]
    fn thrust_without_fuel_is_rejected_with_the_needed_mass() {
        let e = spec(r#"{"duration_s": 2, "dry_mass_kg": 1, "thrust_n": 10, "isp_s": 300}"#)
            .unwrap_err()
            .to_string();
        // 10 N for the 2 s default burn at isp 300: 20 / (300 * 9.80665) kg.
        assert!(e.contains("fuel_mass_kg") && e.contains("0.006798"), "{e}");
        assert!(spec(r#"{"duration_s": 2, "dry_mass_kg": 1}"#).is_ok());
    }

    #[test]
    fn rot_deg_and_forward_axis_set_the_initial_nose() -> R<()> {
        // Rz(-90) turns the default +Y nose onto +X; thrust then pushes along +X.
        let s = spec(
            r#"{"duration_s": 2, "dry_mass_kg": 1, "fuel_mass_kg": 1, "thrust_n": 10, "rot_deg": [0, 0, -90]}"#,
        )?;
        assert!(
            (s.launch_dir - V(1., 0., 0.)).len() < 1e-9,
            "{:?}",
            s.launch_dir
        );
        let tr = solve_flight_trajectory(&s)?;
        let first = tr.samples[0].rot.rot(V::Y);
        let end = tr.samples.last().unwrap().pos;
        assert!((first - V(1., 0., 0.)).len() < 1e-9, "nose {first:?}");
        assert!(end.0 > 9.0 && end.1.abs() < 1e-6, "end {end:?}");
        let z = spec(r#"{"duration_s": 2, "dry_mass_kg": 1, "forward_axis": "-z"}"#)?;
        assert!((z.launch_dir - V(0., 0., -1.)).len() < 1e-9);
        Ok(())
    }

    #[test]
    fn overlapping_burns_report_the_throttle_past_full() -> R<()> {
        let row = |burns: &str| -> R<J> {
            let s = spec(&format!(
                r#"{{"duration_s": 20, "dt_s": 0.1, "dry_mass_kg": 100, "fuel_mass_kg": 50, "thrust_n": 3000, "burns": {burns}}}"#
            ))?;
            Ok(solve_flight_trajectory(&s)?.report("x").0)
        };
        // [5, 10] s runs 1 + 0.5: 0.5 throttle past full for 5 s
        let both =
            row(r#"[{"start_s": 0, "end_s": 10}, {"start_s": 5, "end_s": 15, "throttle": 0.5}]"#)?;
        assert!(
            (both["burn_excess_throttle_s"].f()? - 2.5).abs() < 1e-12,
            "{both:?}"
        );
        let apart =
            row(r#"[{"start_s": 0, "end_s": 5}, {"start_s": 5, "end_s": 15, "throttle": 0.5}]"#)?;
        assert_eq!(apart["burn_excess_throttle_s"], J::Null);
        Ok(())
    }

    #[test]
    fn a_target_tolerance_replaces_the_one_percent_rule() -> R<()> {
        let lob = |tol: &str| {
            spec(&format!(
                r#"{{"duration_s": 120, "dt_s": 0.05, "dry_mass_kg": 100, "fuel_mass_kg": 50, "thrust_n": 3000,
                "burns": [{{"start_s": 0, "end_s": 20}}], "gravity": [0, -9.81, 0],
                "target": {{"position": [4000, 0, 0]{tol}}}}}"#
            ))
        };
        let tolerance = |tol: &str| -> R<f64> {
            solve_flight_trajectory(&lob(tol)?)?.report("x").0["target_tolerance_m"].f()
        };
        assert!((tolerance("")? - 40.).abs() < 1e-9);
        assert_eq!(tolerance(r#", "tolerance_m": 0.25"#)?, 0.25);
        let e = lob(r#", "tolerance_m": 0"#).unwrap_err().to_string();
        assert!(e.contains("target.tolerance_m must be > 0, got 0"), "{e}");
        Ok(())
    }

    #[test]
    fn held_flight_poses_do_not_emit_exhaust() -> R<()> {
        let s =
            spec(r#"{"t0":1.5,"duration_s":2,"dry_mass_kg":1,"fuel_mass_kg":1,"thrust_n":10}"#)?;
        let tr = solve_flight_trajectory(&s)?;
        assert!(tr.sample(1.5).thrust > 0.99);
        assert!(tr.sample(3.499).thrust > 0.99);
        for (t, endpoint) in [
            (1.499, 0),
            (3.5, tr.samples.len() - 1),
            (5., tr.samples.len() - 1),
        ] {
            let held = tr.sample(t);
            assert_eq!(held.pos.a(), tr.samples[endpoint].pos.a());
            assert_eq!(held.thrust, 0.);
            assert_eq!(held.rcs_thruster_weights, [0.; 6]);
        }
        Ok(())
    }

    #[test]
    fn t0_holds_the_initial_state_until_the_solve_starts() {
        let s = FlightTrajectorySpec {
            t0: 1.5,
            vel0: V(4., 0., 0.),
            ..base()
        };
        let tr = solve_flight_trajectory(&s).unwrap();
        assert!(tr.sample(0.).pos.len() < 1e-12);
        assert!(tr.sample(1.5).pos.len() < 1e-12);
        assert!((tr.sample(2.5).pos.0 - 4.).abs() < 1e-9);
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn hundred_k_steps_under_50ms() {
        let s = FlightTrajectorySpec {
            dt: 0.001,
            duration: 100.,
            ..lob()
        };
        let t0 = std::time::Instant::now();
        let tr = solve_flight_trajectory(&s).unwrap();
        assert!(tr.samples.len() > 100_000);
        assert!(t0.elapsed().as_millis() < 50, "took {:?}", t0.elapsed());
    }
}
