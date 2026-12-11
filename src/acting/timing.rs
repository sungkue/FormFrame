//! Action timing (w3g 2.2): anticipation, action, overshoot and settle from the driving limb length
//! and effort. Times in s, amplitudes as fractions of the peak.

/// g (m/s²) of the settle pendulum.
const G: f64 = 9.81;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Phases {
    pub antic_s: f64,
    pub act_s: f64,
    pub settle_s: f64,
    /// Anticipation amplitude, fraction of the peak (negative = away from it).
    pub antic_amp: f64,
    /// Overshoot past the peak at the action end, fraction of the peak.
    pub overshoot: f64,
    /// Settle spring ω (rad/s) and damping ratio ζ.
    pub omega: f64,
    pub zeta: f64,
}

/// Effort factor k(e) = 1.25 − 0.5·e.
pub fn k(e: f64) -> f64 {
    1.25 - 0.5 * e
}

/// Minimum-jerk position 10u³ − 15u⁴ + 6u⁵ for u in 0..1 (clamped).
pub fn min_jerk(u: f64) -> f64 {
    let u = u.clamp(0., 1.);
    u * u * u * (10. + u * (6. * u - 15.))
}

/// T_act = t_base·sqrt(L/L_ref)·k(e)/k(e0)/speed (pendulum scaling); anticipation T_act·(0.25 + 0.5e)
/// at −(0.1 + 0.2e) of the peak (none when `antic` is false); overshoot 0.05 + 0.15e; settle spring
/// ω = sqrt(3g/(2L)) (uniform rod), ζ = 0.7 − 0.3e, T_set = 4/(ζω) (2 % envelope).
pub fn phases(
    t_base: f64,
    limb_m: f64,
    limb_ref_m: f64,
    effort: f64,
    effort0: f64,
    speed: f64,
    antic: bool,
) -> Phases {
    let act_s = t_base * (limb_m / limb_ref_m).sqrt() * k(effort) / k(effort0) / speed;
    let omega = (3. * G / (2. * limb_m)).sqrt();
    let zeta = 0.7 - 0.3 * effort;
    let (antic_s, antic_amp) = if antic {
        (act_s * (0.25 + 0.5 * effort), -(0.1 + 0.2 * effort))
    } else {
        (0., 0.)
    };
    Phases {
        antic_s,
        act_s,
        settle_s: 4. / (zeta * omega),
        antic_amp,
        overshoot: 0.05 + 0.15 * effort,
        omega,
        zeta,
    }
}

impl Phases {
    /// Channel factor at `t` s after the item start (1 = peak): minimum-jerk 0 → antic_amp over
    /// antic_s, → 1 + overshoot over act_s, then 1 + ov·e^(−ζωτ)·cos(ω·sqrt(1−ζ²)·τ) through the
    /// settle and `hold_s` (∞ = held), then minimum-jerk back to 0 over act_s.
    pub fn curve(&self, t: f64, hold_s: f64) -> f64 {
        if t <= 0. {
            return 0.;
        }
        if t < self.antic_s {
            return self.antic_amp * min_jerk(t / self.antic_s);
        }
        let u = t - self.antic_s;
        let top = 1. + self.overshoot;
        if u < self.act_s {
            return self.antic_amp + (top - self.antic_amp) * min_jerk(u / self.act_s);
        }
        let damped = self.omega * (1. - self.zeta * self.zeta).max(0.).sqrt();
        let spring = |tau: f64| {
            1. + self.overshoot * (-self.zeta * self.omega * tau).exp() * (damped * tau).cos()
        };
        let tau = u - self.act_s;
        let back = self.settle_s + hold_s;
        if tau < back {
            spring(tau)
        } else if tau - back < self.act_s {
            spring(back) * (1. - min_jerk((tau - back) / self.act_s))
        } else {
            0.
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_limb_at_default_effort_keeps_the_base_time() {
        // point: T_base 0.35, e = e0 = 0.5, L = L_ref -> T_act 0.35, anticipation 0.5·0.35.
        let p = phases(0.35, 0.6, 0.6, 0.5, 0.5, 1., true);
        assert!((p.act_s - 0.35).abs() < 1e-12);
        assert!((p.antic_s - 0.175).abs() < 1e-12);
        assert!((p.antic_amp + 0.2).abs() < 1e-12);
        assert!((p.overshoot - 0.125).abs() < 1e-12);
        let omega = (3. * 9.81 / 1.2f64).sqrt();
        assert!((p.omega - omega).abs() < 1e-12);
        assert!((p.settle_s - 4. / (0.55 * omega)).abs() < 1e-12);
    }

    #[test]
    fn longer_limbs_and_lower_effort_move_slower() {
        let base = phases(0.3, 0.6, 0.6, 0.5, 0.5, 1., true).act_s;
        assert!((phases(0.3, 2.4, 0.6, 0.5, 0.5, 1., true).act_s - 2. * base).abs() < 1e-12);
        // k(0) / k(0.5) = 1.25 / 1.0
        assert!((phases(0.3, 0.6, 0.6, 0., 0.5, 1., true).act_s - 1.25 * base).abs() < 1e-12);
        assert!((phases(0.3, 0.6, 0.6, 0.5, 0.5, 2., true).act_s - 0.5 * base).abs() < 1e-12);
    }

    #[test]
    fn no_antic_verbs_start_with_the_action() {
        let p = phases(0.12, 0.95, 0.95, 0.6, 0.6, 1., false);
        assert_eq!((p.antic_s, p.antic_amp), (0., 0.));
        assert!(p.curve(0.5 * p.act_s, 0.3) > 0.);
    }

    #[test]
    fn curve_passes_antic_peak_settle_and_returns() {
        let p = phases(0.35, 0.6, 0.6, 0.5, 0.5, 1., true);
        assert_eq!(p.curve(0., 1.), 0.);
        assert!((p.curve(p.antic_s, 1.) - p.antic_amp).abs() < 1e-12);
        let end = p.antic_s + p.act_s;
        assert!((p.curve(end, 1.) - (1. + p.overshoot)).abs() < 1e-12);
        // settled within 2 % of the overshoot envelope after T_set
        assert!((p.curve(end + p.settle_s, 1.) - 1.).abs() <= 0.02 * p.overshoot + 1e-12);
        let back = end + p.settle_s + 1.;
        assert!((p.curve(back + p.act_s, 1.)).abs() < 1e-12);
        assert!(p.curve(back + 0.5 * p.act_s, 1.) > 0.4);
        // held forever
        assert!((p.curve(1e6, f64::INFINITY) - 1.).abs() < 1e-9);
    }

    #[test]
    fn min_jerk_is_symmetric() {
        assert_eq!(min_jerk(0.), 0.);
        assert_eq!(min_jerk(1.), 1.);
        assert!((min_jerk(0.5) - 0.5).abs() < 1e-12);
        assert!((min_jerk(0.3) + min_jerk(0.7) - 1.).abs() < 1e-12);
    }
}
