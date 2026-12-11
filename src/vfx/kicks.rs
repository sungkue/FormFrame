//! Camera kicks: `shake[]` entries with `t`, `trigger` or `curve:"spring"`, applied per view in `Views::shoot`
//! after `evaluate_camera`, which keeps the legacy `frame` entries.
use super::random;
use crate::{
    R, fail,
    json::J,
    math::{Q, V},
    render_types::View,
};

/// Per-axis frequency factors of a spring kick: right/roll, up/pitch, yaw.
const AXIS_FREQ: [f64; 3] = [1., 0.87, 1.13];
/// Rotation weights (roll, pitch, yaw) of `rot_deg`.
const AXIS_ROT: [f64; 3] = [1., 0.6, 0.35];
const SPRING_ONLY: [&str; 5] = ["rot_deg", "freq_hz", "decay_s", "zoom", "seed"];

/// One fired kick: entry `shake[shake]` starting at world second `t_world`.
pub struct Kick {
    pub shake: usize,
    pub t_world: f64,
    pub(super) curve: Curve,
}

#[derive(Clone, Copy)]
pub(super) enum Curve {
    /// Offset (sin(2.31a + 1), cos(3.7a))·amplitude·(1 − a/duration_f) along (right, up),
    /// a = world frames since the kick, 0 <= a < duration_f.
    Linear {
        amplitude: f64,
        duration_f: f64,
    },
    Spring(Spring),
}

/// s_k(age) = e^(−age/decay_s)·sin(2π·freq_hz·AXIS_FREQ[k]·age + φ_k), φ_k ∈ {0, π} from `seed`, so a
/// kick starts at rest. Eye += (right·s_0 + up·s_1)·amplitude; (roll, pitch, yaw) = rot_deg·AXIS_ROT·s;
/// fov ×= 1 − zoom·(age/τ)·e^(1−age/τ), τ = decay_s/2.
#[derive(Clone, Copy)]
pub(super) struct Spring {
    amplitude: f64,
    rot_deg: f64,
    freq_hz: f64,
    decay_s: f64,
    zoom: f64,
    phase: [f64; 3],
}

/// Camera change of one kick at one instant.
struct Pose {
    /// Metres along (right, up).
    offset: [f64; 2],
    /// Degrees of roll (about back), pitch (about right), yaw (about up).
    rot_deg: [f64; 3],
    fov_scale: f64,
}

impl Curve {
    /// Parses one `shake` entry at `path` (`shake[k]`). Call once per entry: fields the curve does not
    /// read are reported as `adjusted`.
    pub(super) fn parse(e: &J, path: &str) -> R<Self> {
        let amplitude = e["amplitude"]
            .f()
            .map_err(|err| format!("{path}.amplitude: {err}"))?;
        let spring = match &e["curve"] {
            J::Null => false,
            c => match c.s()? {
                "linear" => false,
                "spring" => true,
                other => {
                    return fail(&format!(
                        "{path}.curve: unknown '{other}'; expected linear or spring"
                    ));
                }
            },
        };
        let ignore = |fields: &[&str]| {
            for f in fields.iter().filter(|f| e[**f] != J::Null) {
                crate::system::adjusted(
                    &format!("{path}.{f}"),
                    e[*f].clone(),
                    J::Null,
                    "ignored_by_curve",
                );
            }
        };
        if !spring {
            ignore(&SPRING_ONLY);
            let duration_f = e["duration_f"]
                .u()
                .map_err(|err| format!("{path}.duration_f: {err} (frames of a linear kick)"))?;
            return Ok(Self::Linear {
                amplitude,
                duration_f: duration_f as f64,
            });
        }
        ignore(&["duration_f"]);
        let decay_s = e["decay_s"].opt_f(0.12)?;
        if decay_s <= 0. {
            return fail(&format!(
                "{path}.decay_s: {decay_s}; expected > 0 seconds (envelope e^(-age/decay_s))"
            ));
        }
        let zoom = e["zoom"].opt_f(0.)?;
        if !(0.0..1.0).contains(&zoom) {
            return fail(&format!(
                "{path}.zoom: {zoom}; expected 0 <= zoom < 1 (fov x (1 - zoom·k), k peaks at 1)"
            ));
        }
        let mut seed = e["seed"].opt_u(0)? as u32;
        Ok(Self::Spring(Spring {
            amplitude,
            rot_deg: e["rot_deg"].opt_f(0.)?,
            freq_hz: e["freq_hz"].opt_f(14.)?,
            decay_s,
            zoom,
            phase: std::array::from_fn(|_| {
                if random(&mut seed) < 0.5 {
                    0.
                } else {
                    std::f64::consts::PI
                }
            }),
        }))
    }

    /// None before the kick and after a linear kick ends.
    fn pose(self, age: f64, fps: f64) -> Option<Pose> {
        if age < 0. {
            return None;
        }
        match self {
            Self::Linear {
                amplitude,
                duration_f,
            } => {
                let a = age * fps;
                (a < duration_f).then(|| {
                    let w = amplitude * (1. - a / duration_f);
                    Pose {
                        offset: [(a * 2.31 + 1.).sin() * w, (a * 3.7).cos() * w],
                        rot_deg: [0.; 3],
                        fov_scale: 1.,
                    }
                })
            }
            Self::Spring(s) => {
                let env = (-age / s.decay_s).exp();
                let w: [f64; 3] = std::array::from_fn(|k| {
                    env * (std::f64::consts::TAU * s.freq_hz * AXIS_FREQ[k] * age + s.phase[k])
                        .sin()
                });
                let x = age / (0.5 * s.decay_s);
                Some(Pose {
                    offset: [s.amplitude * w[0], s.amplitude * w[1]],
                    rot_deg: std::array::from_fn(|k| s.rot_deg * AXIS_ROT[k] * w[k]),
                    fov_scale: 1. - s.zoom * x * (1. - x).exp(),
                })
            }
        }
    }
}

impl Kick {
    /// True when a `shake` array entry is a kick; the other entries are legacy linear `frame`
    /// entries that `evaluate_camera` keeps.
    pub fn routes(entry: &J) -> bool {
        entry["trigger"] != J::Null
            || entry["t"] != J::Null
            || entry["curve"].s().ok() == Some("spring")
    }

    /// Moves the eye (and target, and `view.shake`) in the camera plane, turns the basis about the
    /// eye and scales the fov (perspective) or focal (ortho). `t_world`: world seconds of the view.
    pub fn apply(&self, view: &mut View, t_world: f64, fps: f64) {
        let Some(p) = self.curve.pose(t_world - self.t_world, fps) else {
            return;
        };
        let turn = |axis: V, deg: f64| {
            let (s, c) = (0.5 * deg.to_radians()).sin_cos();
            Q(axis * s, c)
        };
        let q = turn(view.up, p.rot_deg[2])
            * turn(view.right, p.rot_deg[1])
            * turn(view.back, p.rot_deg[0]);
        let shift = view.right * p.offset[0] + view.up * p.offset[1];
        let to_target = q.rot(view.target - view.eye);
        view.eye = view.eye + shift;
        view.target = view.eye + to_target;
        view.shake = view.shake + shift;
        view.right = q.rot(view.right);
        view.up = q.rot(view.up);
        view.back = q.rot(view.back);
        if p.fov_scale != 1. {
            if view.ortho {
                view.focal /= p.fov_scale;
            } else {
                view.fov *= p.fov_scale;
                view.focal = 0.5 * view.h as f64 / (0.5 * view.fov.to_radians()).tan();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spring(json: &str) -> R<Curve> {
        Curve::parse(&crate::json::parse(json.as_bytes())?, "shake[0]")
    }

    #[test]
    fn spring_starts_at_rest_and_settles_under_one_percent() -> R<()> {
        let c = spring(r#"{"t":1,"curve":"spring","amplitude":0.1,"rot_deg":2,"zoom":0.2}"#)?;
        let p0 = c.pose(0., 24.).ok_or("pose at 0")?;
        assert!(p0.offset.iter().all(|o| o.abs() < 1e-12));
        assert!((p0.fov_scale - 1.).abs() < 1e-12);
        let decay = 0.12;
        let settle = decay * 100f64.ln();
        for k in 0..200 {
            let age = settle + k as f64 * 0.01;
            let p = c.pose(age, 24.).ok_or("pose")?;
            assert!(p.offset.iter().all(|o| o.abs() <= 0.01 * 0.1 + 1e-15));
            assert!(p.rot_deg.iter().all(|r| r.abs() <= 0.01 * 2. + 1e-15));
        }
        assert!(c.pose(-1e-9, 24.).is_none());
        Ok(())
    }

    #[test]
    fn zoom_is_the_critically_damped_pulse() -> R<()> {
        let c = spring(r#"{"t":0,"curve":"spring","amplitude":0,"zoom":0.3,"decay_s":0.2}"#)?;
        // k(t) = (t/τ)e^(1−t/τ) peaks at 1 when t = τ = decay_s/2, then returns to 0
        let at = |age: f64| c.pose(age, 30.).map_or(f64::NAN, |p| p.fov_scale);
        assert!((at(0.1) - 0.7).abs() < 1e-12);
        assert!(at(0.05) > 0.7 && at(0.15) > 0.7);
        assert!((at(5.) - 1.).abs() < 1e-6);
        Ok(())
    }

    #[test]
    fn linear_kick_ends_after_duration() -> R<()> {
        let c = spring(r#"{"t":0,"amplitude":0.05,"duration_f":6}"#)?;
        assert!(c.pose(5.9 / 24., 24.).is_some());
        assert!(c.pose(6. / 24., 24.).is_none());
        Ok(())
    }

    #[test]
    fn routing_and_errors_name_the_field() -> R<()> {
        let j = |s: &str| crate::json::parse(s.as_bytes());
        assert!(Kick::routes(&j(
            r#"{"t":1,"amplitude":0.1,"duration_f":4}"#
        )?));
        assert!(Kick::routes(&j(
            r#"{"frame":3,"curve":"spring","amplitude":0.1}"#
        )?));
        assert!(!Kick::routes(&j(
            r#"{"frame":3,"amplitude":0.1,"duration_f":4}"#
        )?));
        let err = |s: &str| spring(s).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(
            err(r#"{"curve":"spring","amplitude":1,"decay_s":0}"#)
                .starts_with("shake[0].decay_s: 0")
        );
        assert!(
            err(r#"{"curve":"spring","amplitude":1,"zoom":1}"#).starts_with("shake[0].zoom: 1")
        );
        assert!(err(r#"{"curve":"spring"}"#).starts_with("shake[0].amplitude"));
        Ok(())
    }
}
