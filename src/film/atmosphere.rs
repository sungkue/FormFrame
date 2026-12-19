#[path = "atmosphere_pt_sky.rs"]
pub mod pt_sky;
use super::CameraBasis;
use crate::{R, fail, json::*};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudConfig {
    pub rule_rows: Option<[i32; 8]>,
    pub coverage: f32,
    pub erosion: f32,
    pub alto: f32,
    pub cirrus: f32,
    pub storm: f32,
    pub shadow_strength: f32,
    pub seed: f32,
    pub speed: f32,
}

impl Default for CloudConfig {
    fn default() -> Self {
        Self {
            rule_rows: None,
            coverage: 0.50,
            erosion: 0.40,
            alto: 0.30,
            cirrus: 0.22,
            storm: 0.12,
            shadow_strength: 0.45,
            seed: 1.0,
            speed: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtmosphereConfig {
    pub altitude_m: f32,
    pub sun_elevation_deg: f32,
    pub sun_azimuth_deg: f32,
    pub sun_dir: [f32; 3],
    pub sun_color: [f32; 3],
    /// Key-light intensity of the sun in a shot (`atmosphere.sun_intensity`, default `default_sun_intensity`).
    pub sun_intensity: f64,
    pub(crate) auto_sun_intensity: bool,
    pub haze_density: f32,
    pub height_fog_density: f32,
    pub height_fog_falloff: f32,
    pub height_fog_base_y: f32,
    pub volumetric_scatter: f32,
    pub clouds: Option<CloudConfig>,
}

const DEFAULT_SUN_ELEVATION_DEG: f64 = 15.0;
const DEFAULT_HAZE_DENSITY: f64 = 0.00036;

/// Relative optical path length through the atmosphere; a sun below the horizon reads as 0°.
fn airmass(elev_deg: f32) -> f32 {
    let clamped = elev_deg.clamp(0.0, 90.0);
    let s = clamped.to_radians().sin().max(0.02);
    1.0 / (s + 0.15 * (clamped + 3.885).powf(-1.253))
}

/// Direct-sun transmittance of the haze column above `altitude_m`, relative to the default haze.
fn haze_transmittance(elev_deg: f64, haze_density: f64, altitude_m: f64) -> f64 {
    // Vertical column of the 1200 m Mie layer (0.65 of the density). 1 - 0.72² leaves the light scattered
    // into the sun's narrow glow (the sky's Mie g) in the direct beam.
    let column = 0.65 * 1200.0 * (-altitude_m.max(0.0) / 1200.0).exp() * (1.0 - 0.72 * 0.72);
    (-(haze_density - DEFAULT_HAZE_DENSITY) * column * f64::from(airmass(elev_deg as f32)))
        .exp()
        .min(1.35)
}

/// Sun key intensity when the job leaves `sun_intensity` out: 2.4 dimmed by haze, and gone once the refracted
/// disc has set. `sun_color` already carries the clear-air dimming with elevation.
fn default_sun_intensity(elev_deg: f64, haze_density: f64, altitude_m: f64) -> f64 {
    let risen = (1.0 + elev_deg / 0.833).clamp(0.0, 1.0);
    2.4 * risen * haze_transmittance(elev_deg, haze_density, altitude_m)
}

/// Diffuse sky illuminance (klx): IES clear sky, plus the half of the haze-scattered sunlight that goes down.
fn sky_illuminance(elev_deg: f64, haze_transmittance: f64) -> f64 {
    let s = elev_deg.to_radians().sin().max(0.0);
    let direct = 127.5 * (-0.21 / s.max(0.02)).exp() * s;
    let twilight = (0.9 * elev_deg.min(0.0)).exp();
    (0.8 + 15.5 * s.sqrt()) * twilight + 0.5 * direct * (1.0 - haze_transmittance)
}

/// Physical Rayleigh + Mie + ozone slant-path solar transmittance normalized to 45° reference elevation.
pub fn sun_transmittance(elev_deg: f32) -> [f32; 3] {
    let m = airmass(elev_deg);
    let m_ref = airmass(45.0);
    let ext = [0.105f32, 0.215, 0.440];
    let mut raw = [0.0f32; 3];
    for k in 0..3 {
        raw[k] = (-ext[k] * (m - m_ref)).exp().clamp(0.04, 1.35);
    }
    let peak = raw[0].max(raw[1]).max(raw[2]).max(1e-4);
    if peak > 1.0 {
        for v in &mut raw {
            *v /= peak;
        }
    }
    raw
}

pub fn sun_direction(elev_deg: f32, azim_deg: f32) -> [f32; 3] {
    let el = elev_deg.to_radians();
    let az = azim_deg.to_radians();
    let ce = el.cos();
    let dir = [az.sin() * ce, el.sin(), az.cos() * ce];
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2])
        .sqrt()
        .max(1e-6);
    [dir[0] / len, dir[1] / len, dir[2] / len]
}

impl AtmosphereConfig {
    /// Altitude of world Y=0 is `altitude_m`; world coordinates use metres.
    pub fn observer_altitude(&self, world_y: f64) -> f32 {
        (f64::from(self.altitude_m) + world_y).max(0.0) as f32
    }

    pub fn sun_color_at(&self, altitude: f32) -> [f32; 3] {
        let rayleigh = (-altitude / 8000.0).exp();
        let mie = (-altitude / 1200.0).exp();
        let aerosol = ((1.0 - mie) * 0.04 * airmass(self.sun_elevation_deg))
            .exp()
            .min(1.35);
        self.sun_color.map(|c| c.powf(rayleigh) * aerosol)
    }

    pub(crate) fn sun_intensity_at(&self, altitude: f32) -> f64 {
        if !self.auto_sun_intensity || (altitude - self.altitude_m).abs() <= f32::EPSILON {
            return self.sun_intensity;
        }
        default_sun_intensity(
            f64::from(self.sun_elevation_deg),
            f64::from(self.haze_density),
            f64::from(altitude),
        )
    }

    pub(crate) fn fill_scale_at(&self, altitude: f32) -> f64 {
        let elev = f64::from(self.sun_elevation_deg);
        let haze = haze_transmittance(elev, f64::from(self.haze_density), f64::from(altitude));
        (sky_illuminance(elev, haze) / sky_illuminance(DEFAULT_SUN_ELEVATION_DEG, 1.0))
            .clamp(0.25, 2.0)
    }

    /// Multiplier on the rig's default ambient under the physical sky: 1 at the default sun and haze, higher
    /// with a higher sun or more haze. Bounded because the visible sky dome keeps its own brightness.
    #[cfg(test)]
    pub(crate) fn fill_scale(&self) -> f64 {
        self.fill_scale_at(self.altitude_m)
    }

    pub fn parse(j: &J) -> R<Option<Self>> {
        let Some(j) = crate::film::configured(j) else {
            return Ok(None);
        };
        if !matches!(j, J::Obj(_)) {
            return fail(
                "atmosphere must be an object, or false to turn a preset's atmosphere off",
            );
        }
        let altitude_m = j["altitude_m"].opt_f(0.0)?;
        let sun_elevation_deg = j["sun_elevation_deg"].opt_f(DEFAULT_SUN_ELEVATION_DEG)?;
        let sun_azimuth_deg = j["sun_azimuth_deg"].opt_f(-145.0)?;
        let haze_density = j["haze_density"].opt_f(DEFAULT_HAZE_DENSITY)?;
        let height_fog_density = j["height_fog_density"].opt_f(0.0005)?;
        let height_fog_falloff = j["height_fog_falloff"].opt_f(0.03)?;
        let height_fog_base_y = j["height_fog_base_y"].opt_f(0.0)?;
        let volumetric_scatter = j["volumetric_scatter"].opt_f(0.45)?;
        let sun_intensity = j["sun_intensity"].opt_f(default_sun_intensity(
            sun_elevation_deg,
            haze_density,
            altitude_m,
        ))?;
        if ![
            altitude_m,
            sun_elevation_deg,
            sun_azimuth_deg,
            haze_density,
            height_fog_density,
            height_fog_falloff,
            height_fog_base_y,
            volumetric_scatter,
            sun_intensity,
        ]
        .iter()
        .all(|v| v.is_finite())
        {
            return fail("atmosphere numbers must be finite");
        }
        if sun_elevation_deg < 0.0 {
            // `sun_transmittance` reads the air mass of a sun at or above the horizon
            crate::system::adjusted(
                "atmosphere.sun_elevation_deg",
                J::Num(sun_elevation_deg),
                obj([("sun_color_elevation_deg", J::Num(0.0))]),
                "sun_color_at_horizon",
            );
        }
        let clouds = match &j["clouds"] {
            J::Null | J::Bool(false) => None,
            J::Bool(true) => Some(CloudConfig::default()),
            c @ J::Obj(_) => {
                let coverage = c["coverage"].opt_f(0.50)?;
                let erosion = c["erosion"].opt_f(0.40)?;
                let alto = c["alto"].opt_f(0.30)?;
                let cirrus = c["cirrus"].opt_f(0.22)?;
                let storm = c["storm"].opt_f(0.12)?;
                let shadow_strength = c["shadow_strength"].opt_f(0.45)?;
                let seed = c["seed"].opt_f(1.0)?;
                let speed = c["speed"].opt_f(0.0)?;
                if !seed.is_finite() || !speed.is_finite() {
                    return fail("atmosphere.clouds seed and speed must be finite");
                }
                Some(CloudConfig {
                    rule_rows: match &c["layout"] {
                        J::Null => None,
                        mode if mode.s()? == "rules" => Some(weather_front(seed as f32)?),
                        _ => return fail("atmosphere.clouds.layout must be rules"),
                    },
                    coverage: coverage as f32,
                    erosion: erosion as f32,
                    alto: alto as f32,
                    cirrus: cirrus as f32,
                    storm: storm as f32,
                    shadow_strength: shadow_strength as f32,
                    seed: seed as f32,
                    speed: speed as f32,
                })
            }
            _ => return fail("invalid atmosphere.clouds value"),
        };
        let elev = sun_elevation_deg as f32;
        let azim = sun_azimuth_deg as f32;
        Ok(Some(Self {
            altitude_m: altitude_m as f32,
            sun_elevation_deg: elev,
            sun_azimuth_deg: azim,
            sun_dir: sun_direction(elev, azim),
            sun_color: sun_transmittance(elev),
            sun_intensity,
            auto_sun_intensity: j["sun_intensity"] == J::Null,
            haze_density: haze_density as f32,
            height_fog_density: height_fog_density as f32,
            height_fog_falloff: height_fog_falloff as f32,
            height_fog_base_y: height_fog_base_y as f32,
            volumetric_scatter: volumetric_scatter as f32,
            clouds,
        }))
    }
}

fn hash2_atmo(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    h ^= h >> 15;
    h = h.wrapping_mul(0xc2b2_ae3d);
    ((h ^ (h >> 16)) & 0x00ff_ffff) as f32 / 16_777_215.0
}

fn vnoise2_atmo(u: f32, v: f32) -> f32 {
    let xi = u.floor() as i32;
    let yi = v.floor() as i32;
    let fx = u - xi as f32;
    let fy = v - yi as f32;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let a = hash2_atmo(xi, yi) + (hash2_atmo(xi + 1, yi) - hash2_atmo(xi, yi)) * ux;
    let b = hash2_atmo(xi, yi + 1) + (hash2_atmo(xi + 1, yi + 1) - hash2_atmo(xi, yi + 1)) * ux;
    a + (b - a) * uy
}

fn fbm4_atmo(mut u: f32, mut v: f32) -> f32 {
    let (mut sum, mut amp) = (0.0f32, 0.52f32);
    for _ in 0..4 {
        sum += amp * vnoise2_atmo(u, v);
        let nu = u * 1.98 - v * 0.42 + 1.7;
        let nv = u * 0.42 + v * 1.98 - 2.3;
        u = nu;
        v = nv;
        amp *= 0.5;
    }
    sum
}

// Pack two rows per uniform. The periodic majority passes join scattered
// nuclei into weather fronts. Keep the fine 3D cloud turbulence independent.
fn weather_front(seed: f32) -> R<[i32; 8]> {
    let src = r#"<sequence values="BC">
        <convolution neighborhood="Moore" steps="1" in="B" out="C" p="0.5"/>
        <convolution neighborhood="Moore" periodic="True" steps="2">
            <rule in="B" out="C" values="C" sum="5..8"/>
            <rule in="C" out="B" values="B" sum="5..8"/>
        </convolution>
    </sequence>"#;
    let assets = crate::mjcore::Assets::new(std::path::Path::new("."));
    let mut model = crate::mjcore::Program::load(src, [16, 16, 1], &assets)?;
    // The seeded RNG folds negative integers onto positive ones.
    let key = (seed.to_bits().wrapping_mul(0x9e37_79b1) >> 1) as i32;
    let ctx = model.run(key, 8, false)?;
    let mut rows = [0i32; 8];
    for (i, &cell) in ctx.grid.state.iter().enumerate() {
        rows[i / 32] |= i32::from(cell) << (i % 32);
    }
    Ok(rows)
}

// Match GLSL_WEATHER_COV in both the sky and the cloud shadow.
fn weather_threshold(cl: &CloudConfig, x: f32, z: f32) -> f32 {
    let threshold = 0.68 - cl.coverage * 0.42;
    let Some(rows) = &cl.rule_rows else {
        return threshold;
    };
    let axis = |q: f32| {
        let p = q * 2.4;
        let f = p - p.floor();
        (p.floor() as i32 & 15, f * f * (3.0 - 2.0 * f))
    };
    let (i, u) = axis(x);
    let (j, v) = axis(z);
    let row = |y: i32| {
        let bits = rows[(y >> 1) as usize] >> ((y & 1) * 16);
        let a = ((bits >> i) & 1) as f32;
        let b = ((bits >> ((i + 1) & 15)) & 1) as f32;
        a + u * (b - a)
    };
    let a = row(j);
    threshold + 0.13 - 0.26 * (a + v * (row((j + 1) & 15) - a))
}

fn weather_cov(cl: &CloudConfig, x: f32, z: f32) -> f32 {
    let threshold = weather_threshold(cl, x, z);
    let mut merged = cloud_fbm([x, 0.0, z]);
    // The broad field cannot contribute if the base or threshold exceeds 0.55.
    if merged.max(threshold) < 0.55 {
        let wl = cloud_fbm([x * 0.37 + 0.71, 0.5, z * 0.37 + 0.23]);
        merged = merged.max(cloud_smooth(0.42, 0.80, wl) * 0.55);
    }
    ((merged - threshold) / 0.28).clamp(0.0, 1.0)
}

/// Fast CPU cloud shadow factor in `[1 - shadow_strength, 1.0]` matching the GPU cloud-plane layout.
pub fn cloud_shadow_factor_2d(
    wx: f32,
    wz: f32,
    sun_dir: [f32; 3],
    c: &CloudConfig,
    time: f32,
) -> f32 {
    if c.shadow_strength <= 0.0 || c.coverage <= 0.01 {
        return 1.0;
    }
    let sy = sun_dir[1].max(0.08);
    let px = wx + sun_dir[0] * (1400.0 / sy) + time * c.speed * 18.0 + c.seed * 131.0;
    let pz = wz + sun_dir[2] * (1400.0 / sy) + c.seed * 97.0;
    let wq_x = px * 0.00018;
    let wq_z = pz * 0.00018;
    let cov = if c.rule_rows.is_some() {
        weather_cov(c, wq_x, wq_z)
    } else {
        // Preserve legacy ground shadows for existing shots.
        let cell = fbm4_atmo(wq_x, wq_z);
        let mass = fbm4_atmo(wq_x * 0.37 + 0.71, wq_z * 0.37 + 0.23);
        let merged = ((mass - 0.42) / 0.38).clamp(0.0, 1.0) * 0.55;
        let thresh = weather_threshold(c, wq_x, wq_z);
        ((cell.max(merged) - thresh) / 0.28).clamp(0.0, 1.0)
    };
    (1.0 - cov * c.shadow_strength).clamp(0.15, 1.0)
}

fn hg_phase(cos_t: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = (1.0 + g2 - 2.0 * g * cos_t).max(0.01);
    (1.0 - g2) / (4.0 * std::f32::consts::PI * denom * denom.sqrt())
}

fn mean_density(a: f32, b: f32, scale: f32) -> f32 {
    let delta = (b - a).abs() / scale;
    if delta < 0.01 {
        (-(a + b) * 0.5 / scale).exp()
    } else {
        (-a.min(b) / scale).exp() * -(-delta).exp_m1() / delta
    }
}

/// Lowest elevation (radians) the equirect sky covers for an observer at `altitude`: an observer above
/// the cloud base (1200 m) sees the whole lower hemisphere, one below it only down to -0.15.
pub(crate) fn sky_min_el(altitude: f32) -> f32 {
    if altitude > 1200.0 {
        -std::f32::consts::FRAC_PI_2
    } else {
        -0.15
    }
}

pub(crate) fn density_terms(altitude: f32) -> [f32; 3] {
    let r = 0.35 * (-altitude / 8000.0).exp();
    let m = 0.65 * (-altitude / 1200.0).exp();
    [
        r + m,
        r / 16000.0 + m / 2400.0,
        r / (6.0 * 8000.0 * 8000.0) + m / (6.0 * 1200.0 * 1200.0),
    ]
}

fn directional_haze_color(rd: [f32; 3], sun_dir: [f32; 3], sun_color: [f32; 3]) -> [f32; 3] {
    let away = [0.60f32, 0.67, 0.75];
    let horiz = [sun_dir[0], sun_dir[2]];
    let r_horiz = [rd[0], rd[2]];
    let hl = (horiz[0] * horiz[0] + horiz[1] * horiz[1]).sqrt().max(1e-5);
    let rl = (r_horiz[0] * r_horiz[0] + r_horiz[1] * r_horiz[1])
        .sqrt()
        .max(1e-5);
    let sa =
        ((horiz[0] / hl) * (r_horiz[0] / rl) + (horiz[1] / hl) * (r_horiz[1] / rl)).clamp(0.0, 1.0);
    let w = sa * sa * 0.92;
    [
        away[0] * (1.0 - w) + (1.04 * sun_color[0]) * w,
        away[1] * (1.0 - w) + (0.935 * sun_color[1]) * w,
        away[2] * (1.0 - w) + (0.78 * sun_color[2]) * w,
    ]
}

fn clamp_lum(rgb: [f32; 3], cap: f32) -> [f32; 3] {
    let peak = rgb[0].max(rgb[1]).max(rgb[2]);
    if peak > cap {
        let s = cap / peak;
        [rgb[0] * s, rgb[1] * s, rgb[2] * s]
    } else {
        rgb
    }
}

fn hash3_periodic(ix: i32, iy: i32, iz: i32, period: i32, salt: u32) -> [f32; 3] {
    let wx = ix.rem_euclid(period) as u32;
    let wy = iy.rem_euclid(period) as u32;
    let wz = iz.rem_euclid(period) as u32;
    let mix = |s: u32| -> f32 {
        let mut h = wx
            .wrapping_mul(0x9e37_79b1)
            .wrapping_add(wy.wrapping_mul(0x85eb_ca77))
            .wrapping_add(wz.wrapping_mul(0xc2b2_ae3d))
            .wrapping_add(s);
        h ^= h >> 16;
        h = h.wrapping_mul(0x7feb_352d);
        h ^= h >> 15;
        h = h.wrapping_mul(0x846c_a68b);
        h ^= h >> 16;
        (h & 0x00ff_ffff) as f32 / 16_777_216.0
    };
    [
        mix(salt),
        mix(salt.wrapping_add(0x517c_c1b7)),
        mix(salt.wrapping_add(0xa29d_3f11)),
    ]
}

fn worley3_tile(u: f32, v: f32, w: f32, period: i32, salt: u32) -> f32 {
    let pf = period as f32;
    let px = u * pf;
    let py = v * pf;
    let pz = w * pf;
    let ix = px.floor() as i32;
    let iy = py.floor() as i32;
    let iz = pz.floor() as i32;
    let mut min_d2 = 9.0f32;
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let cx = ix + dx;
                let cy = iy + dy;
                let cz = iz + dz;
                let jit = hash3_periodic(cx, cy, cz, period, salt);
                let fx = cx as f32 + jit[0] - px;
                let fy = cy as f32 + jit[1] - py;
                let fz = cz as f32 + jit[2] - pz;
                let d2 = fx * fx + fy * fy + fz * fz;
                if d2 < min_d2 {
                    min_d2 = d2;
                }
            }
        }
    }
    (1.0 - min_d2.sqrt().clamp(0.0, 1.0)).clamp(0.0, 1.0)
}

fn value3_tile(u: f32, v: f32, w: f32, period: i32, salt: u32) -> f32 {
    let pf = period as f32;
    let px = u * pf;
    let py = v * pf;
    let pz = w * pf;
    let ix = px.floor() as i32;
    let iy = py.floor() as i32;
    let iz = pz.floor() as i32;
    let fx = px - ix as f32;
    let fy = py - iy as f32;
    let fz = pz - iz as f32;
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let sz = fz * fz * (3.0 - 2.0 * fz);
    let c = |dx: i32, dy: i32, dz: i32| hash3_periodic(ix + dx, iy + dy, iz + dz, period, salt)[0];
    let x00 = c(0, 0, 0) + (c(1, 0, 0) - c(0, 0, 0)) * sx;
    let x10 = c(0, 1, 0) + (c(1, 1, 0) - c(0, 1, 0)) * sx;
    let x01 = c(0, 0, 1) + (c(1, 0, 1) - c(0, 0, 1)) * sx;
    let x11 = c(0, 1, 1) + (c(1, 1, 1) - c(0, 1, 1)) * sx;
    let y0 = x00 + (x10 - x00) * sy;
    let y1 = x01 + (x11 - x01) * sy;
    y0 + (y1 - y0) * sz
}

fn perlin_fbm_tile(u: f32, v: f32, w: f32) -> f32 {
    value3_tile(u, v, w, 4, 211) * 0.57
        + value3_tile(u, v, w, 8, 337) * 0.29
        + value3_tile(u, v, w, 16, 503) * 0.14
}

fn generate_cloud_noise_3d() -> Vec<u8> {
    const N: usize = 64;
    let mut out = vec![0u8; N * N * N * 4];
    crate::parallel::rows(&mut out, N * N * 4, |z, slice| {
        let w = (z as f32 + 0.5) / N as f32;
        for y in 0..N {
            let v = (y as f32 + 0.5) / N as f32;
            for x in 0..N {
                let u = (x as f32 + 0.5) / N as f32;
                let w1 = worley3_tile(u, v, w, 4, 17);
                let w2 = worley3_tile(u, v, w, 8, 53);
                let w3 = worley3_tile(u, v, w, 16, 109);
                let p = perlin_fbm_tile(u, v, w);
                let w_fbm = w1 * 0.625 + w2 * 0.25 + w3 * 0.125;
                let r = ((p * 0.65 + w_fbm * 0.55 - 0.15) / 0.85).clamp(0.0, 1.0);
                let idx = (y * N + x) * 4;
                slice[idx] = (r * 255.0).round() as u8;
                slice[idx + 1] = (w1 * 255.0).round() as u8;
                slice[idx + 2] = (w2 * 255.0).round() as u8;
                slice[idx + 3] = (w3 * 255.0).round() as u8;
            }
        }
    });
    out
}

fn cloud_smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn cloud_noise(p: [f32; 3]) -> f32 {
    let base = p.map(|v| v.floor() as i32);
    let f = std::array::from_fn::<_, 3, _>(|i| {
        let v = p[i] - p[i].floor();
        v * v * (3.0 - 2.0 * v)
    });
    let hash = |x: i32, y: i32, z: i32| {
        let mut h = (x as u32).wrapping_mul(0x8da6_b343)
            ^ (y as u32).wrapping_mul(0xd816_3841)
            ^ (z as u32).wrapping_mul(0xcb1a_b31f);
        h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
        (h ^ (h >> 15)) as f32 / 4_294_967_295.0
    };
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let plane = |z| {
        mix(
            mix(
                hash(base[0], base[1], z),
                hash(base[0] + 1, base[1], z),
                f[0],
            ),
            mix(
                hash(base[0], base[1] + 1, z),
                hash(base[0] + 1, base[1] + 1, z),
                f[0],
            ),
            f[1],
        )
    };
    mix(plane(base[2]), plane(base[2] + 1), f[2])
}

fn cloud_fbm(p: [f32; 3]) -> f32 {
    (cloud_noise(p)
        + 0.5 * cloud_noise(p.map(|x| x * 2.03))
        + 0.25 * cloud_noise(p.map(|x| x * 4.11)))
        / 1.75
}

fn cloud_texture(p: [f32; 3], tex: &[u8]) -> [f32; 4] {
    let q = p.map(|v| v * 64.0 - 0.5);
    let b = q.map(|v| v.floor() as i32);
    let f = std::array::from_fn::<_, 3, _>(|i| q[i] - q[i].floor());
    let mut out = [0.0; 4];
    for z in 0..2 {
        for y in 0..2 {
            for x in 0..2 {
                let coord = [
                    (b[0] + x).rem_euclid(64) as usize,
                    (b[1] + y).rem_euclid(64) as usize,
                    (b[2] + z).rem_euclid(64) as usize,
                ];
                let weight = (if x == 0 { 1.0 - f[0] } else { f[0] })
                    * (if y == 0 { 1.0 - f[1] } else { f[1] })
                    * (if z == 0 { 1.0 - f[2] } else { f[2] });
                let i = ((coord[2] * 64 + coord[1]) * 64 + coord[0]) * 4;
                for k in 0..4 {
                    out[k] += tex[i + k] as f32 * (weight / 255.0);
                }
            }
        }
    }
    out
}

fn cloud_density(p: [f32; 3], cl: &CloudConfig, time: f32, tex: &[u8]) -> f32 {
    let h = ((p[1] - 1200.0) / 1400.0).clamp(0.0, 1.0);
    let profile = cloud_smooth(0.0, 0.14, h) * cloud_smooth(1.0, 0.35, h);
    if profile <= 0.001 {
        return 0.0;
    }
    let x = (p[0] + time * cl.speed * 18.0 + cl.seed * 131.0) * 0.00018;
    let z = (p[2] + cl.seed * 97.0) * 0.00018;
    let cov = weather_cov(cl, x, z);
    if cov <= 0.001 {
        return 0.0;
    }
    // Keep density, light marching and extinction in step with the balanced GPU sky.
    let uvw = [
        (p[0] + time * cl.speed * 18.0 + cl.seed * 41.0) / 3200.0,
        p[1] / 1800.0,
        (p[2] + cl.seed * 29.0) / 3200.0,
    ];
    let n = cloud_texture(uvw, tex);
    let detail = n[1] * 0.625 + n[2] * 0.25 + n[3] * 0.125;
    let shape = cov * profile * (0.25 + n[0]) + (detail - 0.5) * 0.92;
    if shape <= 0.24 {
        return 0.0;
    }
    let fine = cloud_texture(uvw.map(|x| x * 4.71), tex);
    let edge = fine[1] * 0.51 + fine[2] * 0.32 + fine[3] * 0.17;
    ((shape - 0.24 - cl.erosion * (1.0 - edge) * 0.83) * 4.0).clamp(0.0, 1.0)
}

fn composite_clouds(
    sky: &mut [f32; 3],
    (origin, rd): ([f32; 3], [f32; 3]),
    (sd, sc): ([f32; 3], [f32; 3]),
    haze: [f32; 3],
    cos_t: f32,
    cl: &CloudConfig,
    time: f32,
) {
    if rd[1].abs() <= 0.006 {
        return;
    }
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let storm = cl.storm;
    let dusk = (1.0 - cloud_smooth(0.02, 0.36, sd[1]))
        * cloud_smooth(-0.18, 0.0, sd[1])
        * (-origin[1] / 8000.0).exp();
    if cl.cirrus > 0.01 && (9500.0 - origin[1]) * rd[1] > 0.0 {
        let t = (9500.0 - origin[1]) / rd[1];
        let x = (origin[0] + rd[0] * t) * 0.00011 + cl.seed * 7.3 + time * cl.speed * 0.002;
        let z = (origin[2] + rd[2] * t) * 0.00011 + cl.seed * 3.1;
        let n = cloud_fbm([x * 2.4, 0.2, z * 0.7]);
        let a = cloud_smooth(0.56 - cl.cirrus * 0.22, 0.84, n)
            * cloud_smooth(0.01, 0.14, rd[1].abs())
            * 0.42
            * (1.0 - storm * 0.5);
        for k in 0..3 {
            sky[k] = mix(sky[k], mix(haze[k], sc[k] * 1.1, 0.55), a);
        }
    }
    if cl.alto > 0.01 && (5800.0 - origin[1]) * rd[1] > 0.0 {
        let t = (5800.0 - origin[1]) / rd[1];
        let x = (origin[0] + rd[0] * t) * 0.00024 + cl.seed * 19.1 + time * cl.speed * 0.004;
        let z = (origin[2] + rd[2] * t) * 0.00024 + cl.seed * 11.7;
        let n = cloud_fbm([x, 0.8, z]);
        let a = cloud_smooth(0.58 - cl.alto * 0.28, 0.82, n)
            * cloud_smooth(0.01, 0.16, rd[1].abs())
            * 0.58;
        for k in 0..3 {
            sky[k] = mix(
                sky[k],
                mix(
                    [0.24, 0.28, 0.36][k] * (1.0 - storm * 0.4),
                    sc[k] * 0.95,
                    0.45 + 0.4 * hg_phase(cos_t, 0.65),
                ),
                a,
            );
        }
    }
    if cl.coverage <= 0.01 {
        return;
    }
    static NOISE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let tex = NOISE.get_or_init(generate_cloud_noise_3d);
    let a = (1200.0 - origin[1]) / rd[1];
    let b = (2600.0 - origin[1]) / rd[1];
    let t0 = a.min(b).max(0.0);
    let t1 = a.max(b).min(28000.0);
    if t1 <= t0 {
        return;
    }
    let dt = (t1 - t0) / 28.0;
    let az = rd[0].atan2(rd[2]);
    let el = rd[1].clamp(-1.0, 1.0).asin();
    let gx = ((az / std::f32::consts::TAU + 0.5) * 1024.0).floor() + 0.5;
    let min_el = sky_min_el(origin[1]);
    let gy = (((el - min_el) / (std::f32::consts::FRAC_PI_2 - min_el)) * 512.0).floor() + 0.5;
    let fract = |v: f32| v - v.floor();
    let ign = fract(52.982_918 * fract(0.06711056 * gx + 0.00583715 * gy));
    let mut trans = 1.0;
    let mut acc = [0.0; 3];
    for i in 0..28 {
        if trans < 0.02 {
            break;
        }
        let t = t0 + (i as f32 + mix(0.5, ign, 0.24)) * dt;
        let p = std::array::from_fn(|k| origin[k] + rd[k] * t);
        let d = cloud_density(p, cl, time, tex);
        if d <= 0.002 {
            continue;
        }
        let mut tau = 0.0;
        for ls in 1..=4 {
            let q = std::array::from_fn(|k| p[k] + sd[k] * (ls * ls) as f32 * 65.0);
            tau += cloud_density(q, cl, time, tex) * (2 * ls - 1) as f32 * 65.0 * 0.006;
        }
        let (mut ms, mut a, mut b, mut c) = (0.0, 1.0, 1.0, 1.0);
        for _ in 0..4 {
            let ph = mix(hg_phase(cos_t, 0.62 * c), hg_phase(cos_t, -0.22 * c), 0.42)
                + 0.025 * hg_phase(cos_t, 0.86 * c);
            ms += a * (-tau * b).exp() * (0.55 + 0.45 * ph);
            a *= 0.52;
            b *= 0.38;
            c *= 0.55;
        }
        ms /= 2.05;
        let powder = 0.48 + 0.52 * (1.0 - (-d * 4.5).exp());
        let h = ((p[1] - 1200.0) / 1400.0).clamp(0.0, 1.0);
        let ext = (-d * dt * 0.005).exp();
        for k in 0..3 {
            let amb = mix([0.30, 0.34, 0.42][k], [0.84, 0.88, 0.95][k], h) * (1.0 - storm * 0.45);
            let amb = amb * mix(1., [0.38, 0.43, 0.76][k], dusk);
            let direct = sc[k] * mix(1., [1.74, 0.98, 0.46][k], dusk);
            let rim = cos_t.max(0.).powi(2) * (-tau * 1.8).exp();
            let light =
                direct * (1.8 * ms * powder + rim * dusk) * (1. - storm * 0.42) + amb * 0.36;
            acc[k] += trans * light * (1.0 - ext);
        }
        trans *= ext;
    }
    let fade = cloud_smooth(0.006, 0.11, rd[1].abs()) * 0.96;
    for k in 0..3 {
        sky[k] = mix(sky[k], acc[k] + sky[k] * trans, fade);
    }
}

/// Deterministic lightweight CPU fallback sky matching the physical sun/haze/cloud layout.
pub fn render_sky_hdr_cpu(
    atmo: &AtmosphereConfig,
    cam: &CameraBasis,
    w: usize,
    h: usize,
    time: f32,
) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0f32; 3]; w * h];
    if w == 0 || h == 0 {
        return out;
    }
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let focal = cam.focal.max(1.0) as f32;
    let altitude = atmo.observer_altitude(cam.eye.1);
    let sc = atmo.sun_color_at(altitude);
    let origin = [cam.eye.0 as f32, altitude, cam.eye.2 as f32];
    crate::parallel::rows(&mut out, w, |y, row| {
        let sy = cy - (y as f32 + 0.5);
        for (x, dst) in row.iter_mut().enumerate() {
            let sx = (x as f32 + 0.5) - cx;
            let rx = cam.right.0 as f32 * (sx / focal) + cam.up.0 as f32 * (sy / focal)
                - cam.back.0 as f32;
            let ry = cam.right.1 as f32 * (sx / focal) + cam.up.1 as f32 * (sy / focal)
                - cam.back.1 as f32;
            let rz = cam.right.2 as f32 * (sx / focal) + cam.up.2 as f32 * (sy / focal)
                - cam.back.2 as f32;
            let rl = (rx * rx + ry * ry + rz * rz).sqrt().max(1e-6);
            let rd = [rx / rl, ry / rl, rz / rl];
            *dst = sky_radiance(atmo, origin, sc, rd, time, true);
        }
    });
    out
}

/// Linear HDR sky along the unit ray `rd`; `sun_disc` adds the sharp disc on top of the Mie glow.
fn sky_radiance(
    atmo: &AtmosphereConfig,
    origin: [f32; 3],
    sc: [f32; 3],
    rd: [f32; 3],
    time: f32,
    sun_disc: bool,
) -> [f32; 3] {
    let sd = atmo.sun_dir;
    let altitude = origin[1];
    let rayleigh = (-altitude / 8000.0).exp();
    let mie_density = (-altitude / 1200.0).exp();
    let storm = atmo.clouds.map_or(0.0, |c| {
        c.storm * ((2600.0 - altitude) / 1400.0).clamp(0.0, 1.0)
    });
    let elev = rd[1].clamp(0.0, 1.0);
    let zenith_t = elev.powf(0.45);
    let haze_col = directional_haze_color(rd, sd, sc);
    let zenith_col = [
        0.14 * (1.0 - storm * 0.45),
        0.26 * (1.0 - storm * 0.42),
        0.52 * (1.0 - storm * 0.30),
    ];
    let mut sky = std::array::from_fn(|k| {
        haze_col[k] * 0.85 * (1.0 - zenith_t) * (0.35 * rayleigh + 0.65 * mie_density)
            + zenith_col[k] * zenith_t * rayleigh
    });
    let cos_t = (rd[0] * sd[0] + rd[1] * sd[1] + rd[2] * sd[2]).clamp(-1.0, 1.0);
    let mie = hg_phase(cos_t, 0.72) * 0.65 + hg_phase(cos_t, 0.96) * 0.35;
    for (k, c) in sky.iter_mut().enumerate() {
        *c += sc[k] * mie * 0.75 * (1.0 - storm * 0.55) * mie_density;
    }
    if sun_disc && cos_t > 0.998 {
        // The GPU samples its equirectangular sky texture bilinearly, including the sun.
        let min_el = sky_min_el(altitude);
        let az = rd[0].atan2(rd[2]);
        let el = rd[1].clamp(-1.0, 1.0).asin();
        let tx = (az / std::f32::consts::TAU + 0.5) * 1024.0 - 0.5;
        let ty =
            ((el - min_el) / (std::f32::consts::FRAC_PI_2 - min_el)).clamp(0.0, 1.0) * 512.0 - 0.5;
        let (ix, iy) = (tx.floor(), ty.floor());
        let (fx, fy) = (tx - ix, ty - iy);
        let sample = |x: f32, y: f32| {
            let az = ((x.rem_euclid(1024.0) + 0.5) / 1024.0 - 0.5) * std::f32::consts::TAU;
            let el = min_el
                + (y.clamp(0.0, 511.0) + 0.5) / 512.0 * (std::f32::consts::FRAC_PI_2 - min_el);
            let ce = el.cos();
            let ct = az.sin() * ce * sd[0] + el.sin() * sd[1] + az.cos() * ce * sd[2];
            ((ct - 0.9992) / 0.0007).clamp(0.0, 1.0)
        };
        let a = sample(ix, iy) * (1.0 - fx) + sample(ix + 1.0, iy) * fx;
        let b = sample(ix, iy + 1.0) * (1.0 - fx) + sample(ix + 1.0, iy + 1.0) * fx;
        let disc = a * (1.0 - fy) + b * fy;
        for (k, c) in sky.iter_mut().enumerate() {
            *c += sc[k] * disc * 9.0 * (1.0 - storm * 0.8);
        }
    }
    if let Some(cl) = &atmo.clouds {
        composite_clouds(&mut sky, (origin, rd), (sd, sc), haze_col, cos_t, cl, time);
    }
    clamp_lum(sky, 14.0)
}

/// Linear HDR sky seen from the world origin along `dir` at `time`, for environment lighting.
/// The sharp sun disc is left out because the direct key light carries it; the sunset glow stays.
///
/// Lower horizon: directions with `dir.y < 0` return the horizon haze of their azimuth plus the Mie
/// glow (and any clouds below an observer above them). No ground is modelled, so a caller wanting
/// ground bounce must apply its own albedo there.
pub(crate) fn probe(atmo: &AtmosphereConfig, dir: crate::V, time: f32) -> crate::V {
    let altitude = atmo.observer_altitude(0.0);
    let rd = dir.unit().a().map(|c| c as f32);
    let sc = atmo.sun_color_at(altitude);
    sky_radiance(atmo, [0.0, altitude, 0.0], sc, rd, time, false)
        .map(f64::from)
        .into()
}

/// Mean height-fog density between two heights above the fog base; constant below the base.
fn mean_height_fog(a: f32, b: f32, falloff: f32) -> f32 {
    let (lo, hi) = (a.min(b), a.max(b));
    let below = (-lo / (hi - lo).max(1e-5)).clamp(0.0, 1.0);
    below + (1.0 - below) * mean_density(lo.max(0.0), hi.max(0.0), 1.0 / falloff.max(1e-6))
}

/// Opacity of the film's aerial fog at depth `d`; `v` runs from 0 at the bottom row to 1 at the top.
fn aerial_share(af: &super::AerialFogConfig, d: f64, v: f64) -> f32 {
    let u = ((d - af.near_start) / (af.far_end - af.near_start)).clamp(0.0, 1.0);
    let share = if af.density > 0.0 {
        (1.0 - (-u * af.density).exp()) / (1.0 - (-af.density).exp())
    } else {
        u
    };
    (share * (-v * af.height_falloff.max(0.0)).exp()).clamp(0.0, 1.0) as f32
}

/// `aerial_fog` is the fog the film also draws: only the haze beyond its share is added.
#[allow(clippy::too_many_arguments)]
pub fn apply_atmosphere_cpu(
    hdr: &mut [[f32; 3]],
    z: &[f32],
    emission: &[[f32; 3]],
    w: usize,
    h: usize,
    atmo: &AtmosphereConfig,
    cam: &CameraBasis,
    time: f32,
    aerial_fog: Option<&super::AerialFogConfig>,
) {
    if w == 0 || h == 0 || hdr.len() != w * h {
        return;
    }
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let focal = cam.focal.max(1.0) as f32;
    let sd = atmo.sun_dir;
    let altitude = atmo.observer_altitude(cam.eye.1);
    let sc = atmo.sun_color_at(altitude);
    let terms = density_terms(altitude);
    crate::parallel::rows(hdr, w, |y, row| {
        let sy = cy - (y as f32 + 0.5);
        for (x, pixel) in row.iter_mut().enumerate() {
            let i = y * w + x;
            if z[i] <= 0.0 {
                continue;
            }
            let d = 1.0 / z[i];
            let sx = (x as f32 + 0.5) - cx;
            let (wx, wy, wz, rx, ry, rz) = if cam.ortho {
                let wx = cam.eye.0 as f32
                    + cam.right.0 as f32 * (sx / focal)
                    + cam.up.0 as f32 * (sy / focal)
                    - cam.back.0 as f32 * d;
                let wy = cam.eye.1 as f32
                    + cam.right.1 as f32 * (sx / focal)
                    + cam.up.1 as f32 * (sy / focal)
                    - cam.back.1 as f32 * d;
                let wz = cam.eye.2 as f32
                    + cam.right.2 as f32 * (sx / focal)
                    + cam.up.2 as f32 * (sy / focal)
                    - cam.back.2 as f32 * d;
                (
                    wx,
                    wy,
                    wz,
                    -cam.back.0 as f32,
                    -cam.back.1 as f32,
                    -cam.back.2 as f32,
                )
            } else {
                let dx = cam.right.0 as f32 * (sx / focal) + cam.up.0 as f32 * (sy / focal)
                    - cam.back.0 as f32;
                let dy = cam.right.1 as f32 * (sx / focal) + cam.up.1 as f32 * (sy / focal)
                    - cam.back.1 as f32;
                let dz = cam.right.2 as f32 * (sx / focal) + cam.up.2 as f32 * (sy / focal)
                    - cam.back.2 as f32;
                let dl = (dx * dx + dy * dy + dz * dz).sqrt().max(1e-6);
                (
                    cam.eye.0 as f32 + dx * d,
                    cam.eye.1 as f32 + dy * d,
                    cam.eye.2 as f32 + dz * d,
                    dx / dl,
                    dy / dl,
                    dz / dl,
                )
            };
            let c_shad = atmo.clouds.as_ref().map_or(1.0, |c| {
                if wy + atmo.altitude_m >= 2600.0 {
                    1.0
                } else {
                    cloud_shadow_factor_2d(wx, wz, sd, c, time)
                }
            });
            let em = emission.get(i).copied().unwrap_or([0.0; 3]);
            let mut col = [
                (pixel[0] - em[0]).max(0.0) * c_shad + em[0],
                (pixel[1] - em[1]).max(0.0) * c_shad + em[1],
                (pixel[2] - em[2]).max(0.0) * c_shad + em[2],
            ];
            let start_y = if cam.ortho {
                wy + cam.back.1 as f32 * d
            } else {
                cam.eye.1 as f32
            };
            let fog_y = atmo.altitude_m - atmo.height_fog_base_y;
            let h_den = atmo.height_fog_density
                * mean_height_fog(start_y + fog_y, wy + fog_y, atmo.height_fog_falloff);
            let end_altitude = (wy + atmo.altitude_m).max(0.0);
            let dh = end_altitude - altitude;
            // The quadratic integral has less than 1e-7 relative error within 12 m.
            let density = if dh.abs() < 12.0 {
                terms[0] + dh * (-terms[1] + dh * terms[2])
            } else {
                0.35 * mean_density(altitude, end_altitude, 8000.0)
                    + 0.65 * mean_density(altitude, end_altitude, 1200.0)
            };
            // Rayleigh extinction follows wavelength^-4 relative to green, so haze_density stays the green value.
            let rayleigh = 0.35 * mean_density(altitude, end_altitude, 8000.0);
            let af_t = aerial_fog.map_or(1.0, |af| {
                1.0 - aerial_share(af, f64::from(d), (h - 1 - y) as f64 / h as f64)
            });
            let fog_t = [-0.57f32, 0.0, 1.44].map(|tint| {
                let optical =
                    ((atmo.haze_density * (density + rayleigh * tint) + h_den) * d).clamp(0.0, 8.0);
                1.0 - ((-optical).exp() / af_t.max(1e-4)).min(1.0)
            });
            let haze_col = directional_haze_color([rx, ry, rz], sd, sc);
            let cos_t = (rx * sd[0] + ry * sd[1] + rz * sd[2]).clamp(-1.0, 1.0);
            let scatter =
                atmo.volumetric_scatter * fog_t[1] * (0.25 + 0.75 * hg_phase(cos_t, 0.65));
            for k in 0..3 {
                col[k] =
                    col[k] * (1.0 - fog_t[k]) + haze_col[k] * fog_t[k] + sc[k] * scatter * 0.25;
            }
            *pixel = clamp_lum(col, 14.0);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_front_is_periodic_seeded_and_optional() {
        let c = CloudConfig::default();
        assert_eq!(weather_threshold(&c, 0., 0.), 0.68 - c.coverage * 0.42);
        let rows = weather_front(7.).unwrap();
        assert_eq!(rows, weather_front(7.).unwrap());
        assert_ne!(rows, weather_front(8.).unwrap());
        assert_ne!(weather_front(2.).unwrap(), weather_front(-2.).unwrap());
        assert_ne!(weather_front(-1.).unwrap(), weather_front(4.).unwrap());
        let c = CloudConfig {
            rule_rows: Some(rows),
            ..c
        };
        for i in -8..8 {
            let x = i as f32 * 0.21;
            let a = weather_threshold(&c, x, -0.07);
            let b = weather_threshold(&c, x + 16. / 2.4, -0.07 + 16. / 2.4);
            assert!((a - b).abs() < 1e-5);
        }
    }

    #[test]
    fn rule_shadow_tracks_the_advected_sky_column() {
        let c = CloudConfig {
            rule_rows: Some(weather_front(7.).unwrap()),
            seed: 7.,
            speed: 1.5,
            shadow_strength: 0.5,
            ..Default::default()
        };
        let sun = [0.48, 0.8, -0.36];
        for i in -16..16 {
            let x = i as f32 * 429.;
            let z = i as f32 * 193.;
            let shadow = cloud_shadow_factor_2d(x, z, sun, &c, 3.);
            let px = x + sun[0] * (1400. / sun[1]) + 3. * c.speed * 18. + c.seed * 131.;
            let pz = z + sun[2] * (1400. / sun[1]) + c.seed * 97.;
            let cov = weather_cov(&c, px * 0.00018, pz * 0.00018);
            assert!(((1. - shadow) / c.shadow_strength - cov).abs() < 1e-6);
        }
    }

    #[test]
    fn golden_hour_transmittance_and_cloud_shadows() {
        let golden = sun_transmittance(13.0);
        let noon = sun_transmittance(60.0);
        assert!(golden[0] > golden[2], "13° sun should be warmer than blue");
        assert!(
            golden[0] / golden[2].max(1e-4) > noon[0] / noon[2].max(1e-4),
            "13° sun should be warmer than 60° noon"
        );
        let cl = CloudConfig {
            coverage: 0.85,
            shadow_strength: 0.7,
            ..Default::default()
        };
        let mut min_s = 1.0f32;
        for i in 0..32 {
            let s = cloud_shadow_factor_2d(
                i as f32 * 400.0,
                i as f32 * 250.0,
                [0.5, 0.25, -0.8],
                &cl,
                0.0,
            );
            assert!((0.15..=1.0).contains(&s));
            min_s = min_s.min(s);
        }
        assert!(min_s < 0.95, "dense clouds should cast some ground shadow");
    }

    #[test]
    fn omitted_key_and_fill_follow_sun_and_haze_but_explicit_intensity_stays() {
        let atmo = |s: &str| {
            AtmosphereConfig::parse(&parse(s.as_bytes()).unwrap())
                .unwrap()
                .unwrap()
        };
        let base = atmo("{}");
        assert_eq!(base.sun_intensity, 2.4);
        assert!((base.fill_scale() - 1.0).abs() < 1e-6);

        let hazy = atmo(r#"{"haze_density":0.001}"#);
        assert!(hazy.sun_intensity < base.sun_intensity && hazy.fill_scale() > 1.0);
        let low = atmo(r#"{"sun_elevation_deg":3}"#);
        let high = atmo(r#"{"sun_elevation_deg":50}"#);
        assert!(low.fill_scale() < 1.0 && high.fill_scale() > 1.0);
        assert_eq!(default_sun_intensity(-5.0, DEFAULT_HAZE_DENSITY, 0.0), 0.0);

        let explicit = atmo(r#"{"sun_intensity":3,"haze_density":0.003}"#);
        assert_eq!(explicit.sun_intensity, 3.0);
    }

    #[test]
    fn probe_matches_rendered_sky_without_the_sun_disc() {
        use crate::V;
        let mut atmo = AtmosphereConfig {
            altitude_m: 0.0,
            sun_elevation_deg: 5.0,
            sun_azimuth_deg: 30.0,
            sun_dir: sun_direction(5.0, 30.0),
            sun_color: sun_transmittance(5.0),
            sun_intensity: 2.4,
            auto_sun_intensity: false,
            haze_density: 0.00036,
            height_fog_density: 0.0005,
            height_fog_falloff: 0.03,
            height_fog_base_y: 0.0,
            volumetric_scatter: 0.45,
            clouds: Some(CloudConfig {
                coverage: 0.9,
                speed: 1.0,
                ..Default::default()
            }),
        };
        let render = |atmo: &AtmosphereConfig, dir: V| {
            let back = -dir.unit();
            let right = back.perp();
            let cam = CameraBasis {
                eye: V::default(),
                right,
                up: back.cross(right),
                back,
                focal: 1.0,
                ortho: false,
            };
            V::from(render_sky_hdr_cpu(atmo, &cam, 1, 1, 3.0)[0].map(f64::from))
        };
        let away = V(0.5, 0.6, -0.7);
        let diff = probe(&atmo, away, 3.0) - render(&atmo, away);
        assert!(diff.len() < 1e-2, "cloudy sky differs by {diff:?}");

        atmo.clouds = None;
        let sun = V::from(atmo.sun_dir.map(f64::from));
        let glow = probe(&atmo, sun, 3.0);
        assert!(glow.0 > glow.2, "sunset glow must stay warm: {glow:?}");
        assert!(
            render(&atmo, sun).0 > glow.0 + 1.0,
            "sun disc must be excluded"
        );
        let opposite = probe(&atmo, V(-sun.0, sun.1, -sun.2), 3.0);
        assert!(glow.0 > opposite.0 && opposite.2 > opposite.0);

        let down = probe(&atmo, V(0.0, -1.0, 0.0), 3.0);
        assert!(down.a().iter().all(|c| c.is_finite() && *c > 0.0));
    }
}
