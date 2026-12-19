//! Dual-clock timeline evaluation separating actor simulation time (hitstops + speed ramps)
//! from world/VFX time (speed ramps only). Every floating-point expression matches the legacy
//! `crate::vfx::Clock` call order bit-for-bit.

use crate::vfx::Clock;

/// Pre-evaluated clocks for a single output frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FrameTick {
    pub frame: usize,
    pub out_s: f64,
    pub sim_t: f64,
    pub sim_key_frame: f64,
    pub fx_t: f64,
    pub fx_key_frame: f64,
    pub in_hitstop: bool,
}

/// Paired simulation and world-FX clock evaluator bound to a shot's frame rate.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DualClock<'a> {
    clock: &'a Clock,
    fps: f64,
}

#[allow(dead_code)]
pub(crate) type TimelineEval<'a> = DualClock<'a>;

impl<'a> DualClock<'a> {
    #[inline]
    pub(crate) fn new(clock: &'a Clock, fps: f64) -> Self {
        Self { clock, fps }
    }

    #[allow(dead_code)]
    #[inline]
    pub(crate) fn inner(&self) -> &'a Clock {
        self.clock
    }

    #[allow(dead_code)]
    #[inline]
    pub(crate) fn fps(&self) -> f64 {
        self.fps
    }

    /// Evaluates both clocks at output `frame` using the exact legacy float evaluation order.
    #[inline]
    pub(crate) fn tick(&self, frame: usize) -> FrameTick {
        let out_s = frame as f64 / self.fps;
        let sim_t = self.clock.at(out_s);
        let sim_key_frame = crate::keys::frame(sim_t, self.fps);
        let fx_t = self.clock.world_at(out_s);
        let fx_key_frame = self.clock.world_frame(frame, self.fps);
        let in_hitstop = self.clock.is_hitstop_at(out_s);
        FrameTick {
            frame,
            out_s,
            sim_t,
            sim_key_frame,
            fx_t,
            fx_key_frame,
            in_hitstop,
        }
    }

    /// Evaluates actor simulation seconds for every output frame in `0..=through_frame`.
    pub(crate) fn sim_times(&self, through_frame: usize) -> Vec<f64> {
        (0..=through_frame)
            .map(|f| self.clock.at(f as f64 / self.fps))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    #[test]
    fn hitstop_holds_sim_clock_while_fx_clock_advances_with_speed_ramp() {
        let fps = 30.0;
        let job = parse(
            br#"{
                "hitstops": [{"t": 0.2, "duration_s": 0.2}],
                "time_scale_keys": [
                    {"t": 0.0, "scale": 1.0, "curve": "linear"},
                    {"t": 1.0, "scale": 2.0, "curve": "linear"}
                ]
            }"#,
        )
        .unwrap();
        let clock = Clock::from_job(&job).unwrap();
        let dual: TimelineEval<'_> = DualClock::new(&clock, fps);

        // Bit-for-bit parity with legacy Clock calls across before, during, and after hitstop.
        for f in 0..=20 {
            let tick = dual.tick(f);
            let out_s = f as f64 / fps;
            let raw_sim_t = clock.at(out_s);
            let raw_sim_kf = crate::keys::frame(raw_sim_t, fps);
            let raw_fx_t = clock.world_at(out_s);
            let raw_fx_kf = clock.world_frame(f, fps);
            assert_eq!(tick.frame, f);
            assert_eq!(tick.out_s.to_bits(), out_s.to_bits());
            assert_eq!(tick.sim_t.to_bits(), raw_sim_t.to_bits());
            assert_eq!(tick.sim_key_frame.to_bits(), raw_sim_kf.to_bits());
            assert_eq!(tick.fx_t.to_bits(), raw_fx_t.to_bits());
            assert_eq!(tick.fx_key_frame.to_bits(), raw_fx_kf.to_bits());
            assert_eq!(tick.in_hitstop, clock.is_hitstop_at(out_s));
        }

        // Frame 6 is t=0.2 (hitstop start), frame 12 is t=0.4 (hitstop end).
        let t6 = dual.tick(6);
        let t9 = dual.tick(9);
        let t12 = dual.tick(12);
        let t15 = dual.tick(15);
        assert!(!dual.tick(5).in_hitstop);
        assert!(t6.in_hitstop && t9.in_hitstop && t12.in_hitstop);
        assert!(!t15.in_hitstop);

        // Sim clock and sim key frame stay held flat during hitstop.
        assert_eq!(t6.sim_t.to_bits(), t9.sim_t.to_bits());
        assert_eq!(t9.sim_t.to_bits(), t12.sim_t.to_bits());
        assert_eq!(t6.sim_key_frame.to_bits(), t12.sim_key_frame.to_bits());

        // World/FX clock continues advancing under time_scale_keys through the hitstop.
        assert!(t9.fx_t > t6.fx_t);
        assert!(t12.fx_t > t9.fx_t);
        assert!(t12.fx_key_frame > t6.fx_key_frame);

        // Post-hitstop sim clock resumes advancing.
        assert!(t15.sim_t > t12.sim_t);

        let times = dual.sim_times(15);
        assert_eq!(times.len(), 16);
        for (f, &t) in times.iter().enumerate() {
            assert_eq!(t.to_bits(), clock.at(f as f64 / fps).to_bits());
        }
    }

    #[test]
    fn no_hitstop_or_ramp_keeps_dual_clock_identity() {
        let fps = 24.0;
        let job = parse(br#"{}"#).unwrap();
        let clock = Clock::from_job(&job).unwrap();
        let dual = DualClock::new(&clock, fps);
        for f in [0usize, 1, 7, 24] {
            let tick = dual.tick(f);
            assert!(!tick.in_hitstop);
            assert_eq!(tick.sim_t.to_bits(), tick.fx_t.to_bits());
            assert_eq!(tick.fx_key_frame.to_bits(), (f as f64).to_bits());
        }
        assert!(std::ptr::eq(dual.inner(), &clock));
        assert_eq!(dual.fps(), fps);
    }
}
