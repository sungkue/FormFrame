use crate::{R, fail, json::J, math::V};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Combustion {
    pub origin: V,
    pub width: f32,
    pub resolution: usize,
    pub steps: usize,
    pub start: f64,
    pub duration: f32,
    pub fuel: f32,
    pub smoke: f32,
    pub wind: [f32; 3],
    pub turbulence: f32,
    pub light: f32,
    /// Unit jet axis.
    pub dir: [f32; 3],
    /// Box widths per second, like `wind`. Zero keeps the buoyant campfire.
    pub jet_speed: f32,
    /// Box widths from the minimum corner.
    pub nozzle: [f32; 3],
    pub ground_deflect: f32,
}

impl Combustion {
    pub fn parse(j: &J) -> R<Option<Self>> {
        if *j == J::Null {
            return Ok(None);
        }
        let start = j["t0"].opt_f(0.)?;
        let duration = j["t1"].opt_f(start + 2.)? - start;
        if !(duration > 0. && duration <= 60.) {
            return fail("vfx_combustion.t1 must follow t0 by at most 60 world seconds");
        }
        let [x, y, z] = j["pos"].numbers::<3>()?;
        let resolution = j["resolution"].opt_u(64)?;
        let width = j["width"].opt_f(2.)? as f32;
        let wind = if j["wind"] == J::Null {
            [0.; 3]
        } else {
            j["wind"].numbers::<3>()?.map(|x| x as f32 / width)
        };
        let dir = if j["dir"] == J::Null {
            [0., 1., 0.]
        } else {
            let d = j["dir"].numbers::<3>()?;
            let len = d[0].hypot(d[1]).hypot(d[2]);
            if !(len > 0. && len.is_finite()) {
                return fail("vfx_combustion.dir must have a nonzero length");
            }
            d.map(|x| (x / len) as f32)
        };
        let downward = dir[1] < -0.3;
        let nozzle = if j["nozzle_uv"] != J::Null {
            j["nozzle_uv"].numbers::<3>()?.map(|x| x as f32)
        } else if downward {
            [0.5, 0.85, 0.5]
        } else {
            [0.5, 0.046, 0.5]
        };
        Ok(Some(Self {
            origin: V(x, y, z),
            width,
            resolution,
            steps: j["steps"].opt_u(2 * resolution)?,
            start,
            duration: duration as f32,
            fuel: j["fuel"].opt_f(1.)? as f32,
            smoke: j["smoke"].opt_f(1.)? as f32,
            wind,
            turbulence: j["turbulence"].opt_f(1.)? as f32,
            light: j["light"].opt_f(1.)? as f32,
            dir,
            jet_speed: j["jet_speed"].opt_f(0.)? as f32 / width,
            nozzle,
            ground_deflect: j["ground_deflect"].opt_f(if downward { 1. } else { 0. })? as f32,
        }))
    }

    // A restarted GPU session or a still must reach exactly the same state as a sequence.
    pub fn tick(self, time: f64) -> Option<usize> {
        let age = time - self.start;
        if !age.is_finite() || age <= 0. || age >= f64::from(self.duration) + 3. || self.fuel == 0.
        {
            return None;
        }
        let tick = (age * 60. + 1e-8).floor() as usize;
        (tick > 0).then_some(tick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fire(extra: &str) -> R<Combustion> {
        let j = crate::parse(format!(r#"{{"pos":[0,0,0]{extra}}}"#).as_bytes())?;
        Ok(Combustion::parse(&j)?.unwrap())
    }

    #[test]
    fn legacy_defaults_keep_the_upward_campfire() {
        let c = fire("").unwrap();
        assert_eq!(c.dir, [0., 1., 0.]);
        assert_eq!(c.nozzle, [0.5, 0.046, 0.5]);
        assert_eq!((c.jet_speed, c.ground_deflect), (0., 0.));
    }

    #[test]
    fn jet_direction_picks_the_nozzle_and_ground_defaults() {
        let down = fire(r#","width":4,"dir":[0,-2,0],"jet_speed":12"#).unwrap();
        assert_eq!(down.dir, [0., -1., 0.]);
        assert_eq!(down.nozzle, [0.5, 0.85, 0.5]);
        assert_eq!((down.jet_speed, down.ground_deflect), (3., 1.));

        let side = fire(r#","dir":[3,-0.9,0]"#).unwrap();
        assert_eq!(side.nozzle, [0.5, 0.046, 0.5]);
        assert_eq!(side.ground_deflect, 0.);

        let set = fire(r#","dir":[0,-1,0],"nozzle_uv":[0.2,0.6,0.7],"ground_deflect":0"#).unwrap();
        assert_eq!(set.nozzle, [0.2, 0.6, 0.7]);
        assert_eq!(set.ground_deflect, 0.);
    }

    #[test]
    fn jet_fields_are_validated() {
        let check = |extra: &str| {
            let job = format!(
                r#"{{"op":"shot","renderer":"gpu","frame":0,"output":"fire.png","camera":{{"pos":[0,1,4],"target":[0,1,0]}},"vfx_combustion":{{"pos":[0,0,0]{extra}}}}}"#
            );
            crate::validate::request(&crate::parse(job.as_bytes()).unwrap())
        };
        check(r#","dir":[0,-1,0],"jet_speed":50,"nozzle_uv":[0.05,0.95,0.5],"ground_deflect":2"#)
            .unwrap();
        for (field, bad) in [
            ("dir", "[0,0,0]"),
            ("dir", "[0,1]"),
            ("jet_speed", "-1"),
            ("jet_speed", "50.1"),
            ("nozzle_uv", "[0.5,0.04,0.5]"),
            ("nozzle_uv", "[0.5,0.5,0.96]"),
            ("ground_deflect", "2.1"),
            ("ground_deflect", "-0.1"),
        ] {
            let error = check(&format!(r#","{field}":{bad}"#))
                .unwrap_err()
                .to_string();
            assert!(error.contains(field), "{field} {bad}: {error}");
        }
    }
}
