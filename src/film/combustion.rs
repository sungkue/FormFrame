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
