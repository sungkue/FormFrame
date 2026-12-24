//! Core's physical sky as the path tracer's environment map (`ff-path --sky JOB OUTPUT`).
//! `pathtrace/sky.h` defines the direction mapping and reads the file written by `bake`.

use super::*;
use std::{
    array::from_fn,
    f32::consts::{FRAC_PI_2, PI},
    io::{BufWriter, Write},
    path::Path,
};

/// `pathtrace/atmosphere.py` night_sky(), linear RGB.
const NIGHT: [f32; 3] = [0.015, 0.047, 0.11];
/// Diffuse earth reflectance of Core's `Environment::sky`.
const GROUND: [f32; 3] = [0.23, 0.20, 0.16];
const STEPS: usize = 64;

/// Writes the worker's sky file: u32 width and height, linear RGB f32 texels from the zenith down,
/// then the inclusive f32 CDF of the importance map.
pub fn bake(job: &Path, out: &Path) -> R<()> {
    let j = crate::read_config(job)?;
    let night = match &j["lighting"] {
        J::Null => false,
        v => match v.s()? {
            "auto" => false,
            "night" => true,
            _ => return fail("sky: lighting expects auto or night"),
        },
    };
    let Some(atmo) = AtmosphereConfig::parse(&j["atmosphere"])? else {
        return fail("sky: atmosphere is required");
    };
    let key = j["camera_keys"].list()?.first().map(|k| &k["pos"]);
    let pos = key
        .filter(|p| **p != J::Null)
        .unwrap_or(&j["camera"]["pos"]);
    let eye = if *pos == J::Null {
        [0.; 3]
    } else {
        pos.numbers()?
    };
    // 24 is the path renderer's default rate, not Core's 30.
    let fps = crate::tracks::rate(&j["fps"], 24.)?;
    let frame = j["frame"].opt_u(j["start_frame"].opt_u(0)?)?;
    // Core's cinematic bake: two texels per output pixel around the horizon, at most 4096.
    let pixels = j["width"].opt_u(j["size"].opt_u(960)?)?;
    let w = pixels
        .saturating_mul(2)
        .clamp(1024, 4096)
        .next_power_of_two();

    // Claimed first: an output that already exists fails before the slow part.
    let file = crate::Output::new(out)?;
    let sky = Sky::new(atmo, eye, (frame as f64 / fps) as f32, night);
    let env = sky.environment(w);
    let cdf = importance(&env, w)?;
    let mut dst = BufWriter::new(&file.file);
    for n in [w, env.len() / w] {
        dst.write_all(&(n as u32).to_le_bytes())?;
    }
    for v in env.iter().flatten().chain(&cdf) {
        dst.write_all(&v.to_le_bytes())?;
    }
    dst.flush()?;
    drop(dst);
    file.seal_buffered()?.publish()
}

/// Same weights as `prepare.setup`: luminance averaged over 3x3 texels, so bilinear lookups never
/// meet light in a bin without mass, times the texel's solid angle.
fn importance(env: &[[f32; 3]], w: usize) -> R<Vec<f32>> {
    let h = env.len() / w;
    let lum: Vec<f64> = env
        .iter()
        .map(|c| f64::from(0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]))
        .collect();
    let mut total = 0f64;
    let mut sums = Vec::with_capacity(env.len());
    for y in 0..h {
        let weight = ((y as f64 + 0.5) * std::f64::consts::PI / h as f64).sin();
        let near = [y.saturating_sub(1), y, (y + 1).min(h - 1)];
        let column = |x: usize| near.iter().map(|r| lum[r * w + x]).sum::<f64>();
        for x in 0..w {
            total += weight * (column((x + w - 1) % w) + column(x) + column((x + 1) % w));
            sums.push(total);
        }
    }
    if !(total > 0. && total.is_finite()) {
        return fail("sky: environment has no finite light");
    }
    Ok(sums.iter().map(|s| (s / total) as f32).collect())
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Centre of a texel, inverse of `sky()` in pathtrace/sky.h. The map is `2h` by `h`.
fn direction(x: usize, y: usize, h: usize) -> [f32; 3] {
    let step = PI / h as f32;
    let (st, ct) = ((y as f32 + 0.5) * step).sin_cos();
    let (sp, cp) = (PI - (x as f32 + 0.5) * step).sin_cos();
    [st * cp, ct, -st * sp]
}

fn solid_angle(y: usize, h: usize) -> f32 {
    let step = PI / h as f32;
    step * 2. * ((y as f32 + 0.5) * step).sin() * (0.5 * step).sin()
}

/// The shader's form: `hg_phase` above floors the denominator and flattens the sun's glow.
fn phase(cos_t: f32, g: f32) -> f32 {
    let d = ((1. - g) * (1. - g) + 2. * g * (1. - cos_t)).max(1e-5);
    (1. - g * g) / (4. * PI * d * d.sqrt())
}

fn cloud_fbm5(p: [f32; 3]) -> f32 {
    let octave = |s: f32| cloud_noise(p.map(|v| v * s));
    (octave(1.)
        + 0.5 * octave(2.03)
        + 0.25 * octave(4.11)
        + 0.125 * octave(8.17)
        + 0.0625 * octave(16.31))
        / 1.9375
}

fn cumulus_height(y: f32) -> f32 {
    ((y - 1200.) / 1400.).clamp(0., 1.)
}

fn cumulus_profile(y: f32) -> f32 {
    let h = cumulus_height(y);
    cloud_smooth(0., 0.14, h) * (1. - cloud_smooth(0.35, 1., h))
}

/// CPU port of `vol_sky_bake_fs` (gpu/shaders.rs) with `u_cloud_detail` on, the cinematic
/// profile. Constants and order follow the shader; change both together. Twilight differs: the shader
/// keeps a day sky under a sun that has set, here it darkens into `NIGHT`.
struct Sky {
    atmo: AtmosphereConfig,
    /// World x, altitude, world z in metres.
    origin: [f32; 3],
    /// Sun colour; black at night.
    sun: [f32; 3],
    /// Seconds times cloud speed, the shader's `time_off`.
    drift: f32,
    night: bool,
    noise: Vec<u8>,
}

impl Sky {
    fn new(atmo: AtmosphereConfig, eye: [f64; 3], time: f32, night: bool) -> Self {
        let altitude = atmo.observer_altitude(eye[1]);
        Self {
            origin: [eye[0] as f32, altitude, eye[2] as f32],
            sun: if night {
                [0.; 3]
            } else {
                atmo.sun_color_at(altitude)
            },
            drift: atmo.clouds.map_or(0., |c| c.speed * time),
            night,
            noise: if atmo.clouds.is_some() {
                generate_cloud_noise_3d()
            } else {
                Vec::new()
            },
            atmo,
        }
    }

    /// Share of daylight left: 1 with the sun up, 0 from 18 degrees below the horizon.
    fn daylight(&self) -> f32 {
        if self.night {
            0.
        } else {
            cloud_smooth(-0.309, 0., self.atmo.sun_dir[1])
        }
    }

    fn environment(&self, w: usize) -> Vec<[f32; 3]> {
        let h = w / 2;
        let step = PI / h as f32;
        let elevation = |y: usize| FRAC_PI_2 - (y as f32 + 0.5) * step;
        let lowest = sky_min_el(self.origin[1]);
        let rows = h - ((lowest + FRAC_PI_2) / step) as usize;
        let mut env = vec![[0f32; 3]; w * h];
        // Only the rows that hold sky, so every thread gets cloud work.
        crate::parallel::rows(&mut env[..w * rows], w, |y, row| {
            for (x, texel) in row.iter_mut().enumerate() {
                let jitter = [x as f32 + 0.5, (h - y) as f32 - 0.5];
                *texel = self.radiance(direction(x, y, h), jitter).0;
            }
        });

        let key = self.key_light();
        // An observer above the cumulus base sees sky and clouds all the way down, as in Core.
        if lowest > -FRAC_PI_2 {
            let sun_y = self.atmo.sun_dir[1].max(0.);
            let mut lit = key.map(|e| f64::from(e * sun_y));
            for (y, row) in env[..w * (h / 2)].chunks_exact(w).enumerate() {
                let weight = f64::from(solid_angle(y, h) * elevation(y).sin());
                for texel in row {
                    for k in 0..3 {
                        lit[k] += f64::from(texel[k]) * weight;
                    }
                }
            }
            let ground: [f32; 3] = from_fn(|k| GROUND[k] * lit[k] as f32 / PI);
            for (y, row) in env.chunks_exact_mut(w).enumerate().skip(h / 2) {
                // Horizon haze fades into the ground over the band Core still draws as sky.
                let haze = cloud_smooth(lowest, 0., elevation(y));
                for texel in row {
                    *texel = from_fn(|k| mix(ground[k], texel[k], haze));
                }
            }
        }
        self.add_key(&mut env, w, key);
        env
    }

    /// Core's key light as irradiance facing the sun: its shader lights a white Lambert surface
    /// to intensity / 1.6. Includes the cloud shadow at the camera.
    fn key_light(&self) -> [f32; 3] {
        let e = self.atmo.sun_intensity_at(self.origin[1]).max(0.) as f32 / 1.6
            * PI
            * self.cloud_shadow();
        self.sun.map(|c| c * e)
    }

    /// The shader's `cloud_shadow_2d` at the camera.
    fn cloud_shadow(&self) -> f32 {
        let (eye, sd) = (self.origin, self.atmo.sun_dir);
        match &self.atmo.clouds {
            Some(c) if eye[1] < 2600. && c.shadow_strength > 0. && c.coverage > 0.01 => {
                let reach = 1400. / sd[1].max(0.08);
                let cov = self.coverage(c, eye[0] + sd[0] * reach, eye[2] + sd[2] * reach);
                (1. - cov * c.shadow_strength).clamp(0.15, 1.)
            }
            _ => 1.,
        }
    }

    /// Adds the key light's energy at the sun. What the clouds let through stays a sharp solar
    /// disc. The rest of Core's key fills the disc Core draws, so a covered sun reads as a glow
    /// and casts softer shadows instead of showing a hard dot in front of the cloud.
    fn add_key(&self, env: &mut [[f32; 3]], w: usize, key: [f32; 3]) {
        let h = w / 2;
        let step = PI / h as f32;
        let sd = self.atmo.sun_dir;
        let shadow = self.cloud_shadow();
        let clear = self.radiance(sd, [0.5; 2]).1.min(shadow) / shadow;
        let sun_theta = sd[1].clamp(-1., 1.).acos();
        let mut texels = Vec::new();
        let mut sums = [0f32; 2];
        for y in 0..h {
            if ((y as f32 + 0.5) * step - sun_theta).abs() > 0.05 + step {
                continue;
            }
            let solid = solid_angle(y, h);
            for x in 0..w {
                let rd = direction(x, y, h);
                // Squared chord: acos of a dot product is too coarse at these angles in f32.
                let d2: f32 = (0..3).map(|k| (rd[k] - sd[k]) * (rd[k] - sd[k])).sum();
                let disc = (0.5 + (0.266f32.to_radians() - d2.sqrt()) / step).clamp(0., 1.);
                let glow = ((0.0008 - d2 * 0.5) / 0.0007).clamp(0., 1.);
                if disc > 0. || glow > 0. {
                    sums[0] += disc * solid;
                    sums[1] += glow * solid;
                    texels.push((y * w + x, disc, glow));
                }
            }
        }
        for (i, disc, glow) in texels {
            // The part of a setting sun below the horizon lights nothing.
            if i < w * (h / 2) {
                let share = disc * clear / sums[0] + glow * (1. - clear) / sums[1];
                for k in 0..3 {
                    env[i][k] += key[k] * share;
                }
            }
        }
    }

    fn sample(&self, p: [f32; 3]) -> [f32; 4] {
        cloud_texture(p, &self.noise)
    }

    fn coverage(&self, c: &CloudConfig, x: f32, z: f32) -> f32 {
        weather_cov(
            c,
            (x + self.drift * 18. + c.seed * 131.) * 0.00018,
            (z + c.seed * 97.) * 0.00018,
        )
    }

    /// `cloud_density_cov`: `cov` is the coverage of the column through `p`.
    fn density(&self, c: &CloudConfig, p: [f32; 3], cov: f32) -> f32 {
        let profile = cumulus_profile(p[1]);
        if profile <= 0.001 || cov <= 0.001 {
            return 0.;
        }
        let (t, h) = (self.drift, cumulus_height(p[1]));
        let uvw = [
            (p[0] + t * 18. + c.seed * 41.) / 3200. + t * (h - 0.32) * 0.0015,
            p[1] / 1800. - t * 0.0006,
            (p[2] + c.seed * 29.) / 3200. + t * h * 0.0005,
        ];
        let warp = self.sample(uvw.map(|v| v * 1.83));
        let n = self.sample(from_fn(|k| uvw[k] + (warp[k + 1] - 0.46) * 0.063));
        let lobes = n[1] * 0.625 + n[2] * 0.25 + n[3] * 0.125;
        let shape = cov * profile * (0.25 + n[0]) + (lobes - 0.5) * 0.92;
        let dome = (n[0] - 0.5) * 0.42 - (n[1] - 0.46) * 0.26;
        let body = shape + dome - 0.27 - c.erosion * 0.47;
        // Empty even with the most favourable edge noise.
        if body + 0.84 * (c.erosion * 0.80).max(c.erosion * -0.69) < 0. {
            return 0.;
        }
        let flow = [t * 0.0007, t * -0.0012, t * 0.0009];
        let fine = self.sample(from_fn(|k| uvw[k] * 4.71 + flow[k]));
        let detail = fine[1] * 0.51 + fine[2] * 0.32 + fine[3] * 0.17;
        let q: [f32; 3] = from_fn(|k| uvw[k] * 13.1 + (fine[k + 1] - 0.5) * 0.21 + flow[k] * 2.3);
        let wisps = self.sample(q);
        let billow = (wisps[1] - 0.46) * 0.57 + (wisps[2] - 0.46) * 0.29 + (wisps[3] - 0.46) * 0.14;
        let curl = self.sample(from_fn(|k| q[k] * 2.73 + (wisps[k + 1] - 0.46) * 0.18));
        let edge = (detail - 0.46) * 0.74 + billow * 0.52 + (curl[1] - 0.46) * 0.22;
        cloud_smooth(0., 0.22, body + c.erosion * edge * 0.84) * (cov * profile * 3.).min(1.)
    }

    /// Optical depth from `p` towards the sun.
    fn sun_depth(&self, c: &CloudConfig, p: [f32; 3]) -> f32 {
        (1..=4)
            .map(|i| {
                let reach = (i * i * i) as f32 * 25.;
                let q: [f32; 3] = from_fn(|k| p[k] + self.atmo.sun_dir[k] * reach);
                if cumulus_profile(q[1]) <= 0.001 {
                    return 0.;
                }
                self.density(c, q, self.coverage(c, q[0], q[2]))
                    * ((3 * i * i - 3 * i + 1) as f32 * 25. * 0.006)
            })
            .sum()
    }

    /// Opacity and relief of the altocumulus deck, `t` metres along `rd`.
    fn altocumulus(&self, c: &CloudConfig, rd: [f32; 3], t: f32) -> (f32, f32) {
        let x = (self.origin[0] + rd[0] * t) * 0.00064 + c.seed * 19.1 + self.drift * 0.004;
        let z = (self.origin[2] + rd[2] * t) * 0.00064 + c.seed * 11.7;
        let field = cloud_fbm5([x, 0.8, z]);
        let (mut depth, mut occlusion) = (0f32, 0f32);
        for k in 0..6 {
            let h = (k as f32 + 0.5) / 6. - 0.5;
            let reach = h * 0.18 / rd[1].abs().max(0.08);
            let base = [x * 1.1, self.drift * 0.001, z * 2.2];
            let mut q: [f32; 3] = from_fn(|i| base[i] + rd[i] * reach);
            let warp = self.sample(q.map(|v| v * 0.39));
            q = from_fn(|i| q[i] + (warp[i + 1] - 0.46) * 0.09);
            let rough = self.sample(q.map(|v| v * 3.3)).map(|v| v - 0.46);
            q = from_fn(|i| q[i] + rough[i + 1] * 0.12);
            let body = field - h.abs() * 0.22 + rough[1] * 0.24 + rough[2] * 0.14 + rough[3] * 0.07;
            let d = cloud_smooth(0.48, 0.72, body + (self.sample(q)[0] - 0.5) * 0.49);
            depth += d;
            occlusion += d * self.sample(from_fn(|i| q[i] + self.atmo.sun_dir[i] * 0.055))[0];
        }
        let opacity = cloud_smooth(
            0.57 - c.alto * 0.28,
            0.78,
            mix(field, 0.36 + depth * 0.068, 0.75),
        );
        (
            opacity * cloud_smooth(0.01, 0.16, rd[1].abs()) * 0.58,
            ((0.54 - occlusion / depth.max(0.01)) * 1.3).clamp(-0.26, 0.26),
        )
    }

    /// Linear radiance along the unit ray `rd`, and the share of light the cumulus layer passes.
    /// `jitter` is the shader's `gl_FragCoord`.
    fn radiance(&self, rd: [f32; 3], jitter: [f32; 2]) -> ([f32; 3], f32) {
        let (sd, eye, day) = (self.atmo.sun_dir, self.origin, self.daylight());
        let sc = self.sun.map(|c| c * day);
        let cloud_storm = self.atmo.clouds.map_or(0., |c| c.storm);
        let storm = cloud_storm * ((2600. - eye[1]) / 1400.).clamp(0., 1.);
        let rayleigh = (-eye[1] / 8000.).exp();
        let mie_density = (-eye[1] / 1200.).exp();
        let cos_t = (rd[0] * sd[0] + rd[1] * sd[1] + rd[2] * sd[2]).clamp(-1., 1.);
        let zenith_t = rd[1].clamp(0., 1.).powf(0.45);
        let low_sun = if self.night {
            0.
        } else {
            (1. - cloud_smooth(0.02, 0.36, sd[1])) * rayleigh
        };
        let dusk = low_sun * cloud_smooth(-0.18, 0., sd[1]);
        let night_at = |y: f32| NIGHT.map(|c| c * (0.27 + 1.65 * (-5. * y).exp()));
        let night = (night_at(0.), night_at(1.), night_at(rd[1].max(0.)));
        let (haze, zenith, mut sky) = if day == 0. {
            night
        } else {
            let sc = self.sun;
            let haze = directional_haze_color(rd, sd, sc);
            let zenith = [
                0.14 * (1. - storm * 0.45),
                0.26 * (1. - storm * 0.42),
                0.52 * (1. - storm * 0.30),
            ];
            let cool = low_sun * cloud_smooth(0., 0.68, rd[1]);
            let band = dusk * cos_t.max(0.).powi(2) * (-(rd[1] - sd[1]).abs() * 4.5).exp();
            let mie = (phase(cos_t, 0.72) * 0.65 + phase(cos_t, 0.96) * 0.35)
                * 0.75
                * (1. - storm * 0.55)
                * mie_density;
            let disc = ((cos_t - 0.9992) / 0.0007).clamp(0., 1.) * 9. * (1. - storm * 0.8);
            let sky = from_fn(|k| {
                mix(
                    haze[k] * 0.85 * (0.35 * rayleigh + 0.65 * mie_density),
                    zenith[k] * rayleigh,
                    zenith_t,
                ) * mix(1., [0.29, 0.46, 0.72][k], cool)
                    + sc[k] * (band * [0.92, 0.16, 0.09][k] + mie + disc)
            });
            let blend = |a: [f32; 3], b: [f32; 3]| from_fn(|k| mix(a[k], b[k], day));
            (
                blend(night.0, haze),
                blend(night.1, zenith),
                blend(night.2, sky),
            )
        };
        // Shader peak. The clamp also drops negative light from out-of-range cloud settings.
        let capped = |sky| clamp_lum(sky, 14.).map(|v| v.clamp(0., 14.));
        let Some(c) = self.atmo.clouds.filter(|_| rd[1].abs() > 0.006) else {
            return (capped(sky), 1.);
        };
        // Core's cloud fill light is daytime skylight.
        let skylight: [f32; 3] = NIGHT.map(|c| mix(c, 1., day));
        let deck = |height: f32| Some((height - eye[1]) / rd[1]).filter(|t| *t > 0.);

        if c.cirrus > 0.01
            && let Some(t) = deck(9500.)
        {
            let x = (eye[0] + rd[0] * t) * 0.00011 + c.seed * 7.3 + self.drift * 0.002;
            let z = (eye[2] + rd[2] * t) * 0.00011 + c.seed * 3.1;
            let n = cloud_fbm([x * 2.4, 0.2, z * 0.7]);
            let a = cloud_smooth(0.56 - c.cirrus * 0.22, 0.84, n)
                * cloud_smooth(0.01, 0.14, rd[1].abs())
                * 0.42
                * (1. - cloud_storm * 0.5);
            sky = from_fn(|k| mix(sky[k], mix(haze[k], sc[k] * 1.1, 0.55), a));
        }
        if c.alto > 0.01
            && let Some(t) = deck(5800.)
        {
            let (a, relief) = self.altocumulus(&c, rd, t);
            let lit = 0.45 + 0.4 * phase(cos_t, 0.65);
            sky = from_fn(|k| {
                let shade = [0.24, 0.28, 0.36][k] * (1. - cloud_storm * 0.4) * skylight[k];
                let warm = mix(1., [1.8, 0.92, 0.65][k], dusk);
                mix(
                    sky[k],
                    mix(shade, sc[k] * 0.95, lit) * (1. + relief) * warm,
                    a,
                )
            });
        }
        let mut passed = 1.;
        let (a, b) = ((1200. - eye[1]) / rd[1], (2600. - eye[1]) / rd[1]);
        let (t0, t1) = (a.min(b).max(0.), a.max(b).min(28000.));
        if c.coverage > 0.01 && t1 > t0 {
            let dt = (t1 - t0) / STEPS as f32;
            let fract = |v: f32| v - v.floor();
            let ign = fract(52.982_918 * fract(0.06711056 * jitter[0] + 0.00583715 * jitter[1]));
            let wrap = cos_t.max(0.).powi(6);
            let mut acc = [0f32; 3];
            let mut trans = 1f32;
            for i in 0..STEPS {
                if trans < 0.02 {
                    break;
                }
                let t = t0 + (i as f32 + mix(0.5, ign, 0.055)) * dt;
                let p: [f32; 3] = from_fn(|k| eye[k] + rd[k] * t);
                if cumulus_profile(p[1]) <= 0.001 {
                    continue;
                }
                let cov = self.coverage(&c, p[0], p[2]);
                let d = self.density(&c, p, cov);
                if d <= 0.002 {
                    continue;
                }
                // Without a sun there is no beam to shadow.
                let tau = if day == 0. { 0. } else { self.sun_depth(&c, p) };
                let h = cumulus_height(p[1]);
                let (lobe, iso) = (0.62 + 0.95 * wrap, 0.80 + 0.30 * h);
                let (mut scatter, mut oa, mut ob, mut oc) = (0f32, 1f32, 1.32f32, 1f32);
                for _ in 0..3 {
                    scatter += oa * (-tau * ob).exp() * mix(iso, lobe, oc);
                    oa *= 0.45;
                    ob *= 0.36;
                    oc *= 0.4;
                }
                // Thin sunlit edges lack in-scattered light when seen away from the sun.
                scatter *= 1. - 0.25 * (-tau * 2.).exp() * (1. - wrap);
                let open = 1. - self.density(&c, [p[0], p[1] + 95., p[2]], cov);
                let openness = mix(0.17, 0.76, cloud_smooth(0., 0.85, h)) + open * 0.32;
                let air = 1. - (-t * (0.000026 * rayleigh + 0.000035 * mie_density)).exp();
                let ext = (-d * dt * 0.0065).exp();
                for k in 0..3 {
                    let fill = mix([0.30, 0.34, 0.42][k], [0.84, 0.88, 0.95][k], h)
                        * (1. - cloud_storm * 0.45)
                        * mix(1., [0.38, 0.43, 0.76][k], dusk)
                        * skylight[k]
                        * (0.22 + 0.8 * openness)
                        + haze[k] * 0.045 * (1. - h);
                    let beam = sc[k] * mix(1., [1.56, 1.00, 0.56][k], dusk);
                    let light = fill + beam * scatter * (1. - cloud_storm * 0.48);
                    let far = mix(zenith[k], haze[k], 1. - zenith_t);
                    acc[k] += trans * mix(light, far, air) * (1. - ext);
                }
                trans *= ext;
            }
            let fade = cloud_smooth(0.006, 0.11, rd[1].abs());
            sky = from_fn(|k| mix(sky[k], acc[k] + sky[k] * trans, fade));
            passed = mix(1., trans, fade);
        }
        (capped(sky), passed)
    }
}

#[cfg(test)]
mod sky_tests {
    use super::*;

    fn atmo(text: &str) -> AtmosphereConfig {
        AtmosphereConfig::parse(&parse(text.as_bytes()).unwrap())
            .unwrap()
            .unwrap()
    }

    #[test]
    fn key_light_keeps_its_energy_and_lands_on_the_sun() {
        let (w, h) = (512, 256);
        let bake = |intensity: f64| {
            let mut a = atmo(r#"{"sun_elevation_deg":38,"sun_azimuth_deg":60}"#);
            a.sun_intensity = intensity;
            let sky = Sky::new(a, [0.; 3], 0., false);
            let env = sky.environment(w);
            (sky, env)
        };
        let ((sky, lit), (_, dark)) = (bake(3.2), bake(0.));
        let beam: f32 = (0..w * h / 2)
            .map(|i| (lit[i][1] - dark[i][1]) * solid_angle(i / w, h))
            .sum();
        let expected = 2. * PI * sky.sun[1];
        assert!((beam / expected - 1.).abs() < 0.01, "{beam} {expected}");

        let peak = (0..w * h)
            .max_by(|a, b| lit[*a][1].total_cmp(&lit[*b][1]))
            .unwrap();
        // The lookup of pathtrace/sky.h.
        let sd = sky.atmo.sun_dir;
        let u = 0.5 - (-sd[2]).atan2(sd[0]) / (2. * PI);
        let v = sd[1].acos() / PI;
        assert!(((peak % w) as f32 + 0.5 - u * w as f32).abs() <= 1.);
        assert!(((peak / w) as f32 + 0.5 - v * h as f32).abs() <= 1.);
    }

    #[test]
    fn the_sky_darkens_into_night_as_the_sun_sinks() {
        let up = |elevation: f64, rd: [f32; 3]| {
            let a = atmo(&format!(r#"{{"sun_elevation_deg":{elevation}}}"#));
            let c = Sky::new(a, [0.; 3], 0., false).radiance(rd, [0.5; 2]).0;
            0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
        };
        for rd in [[0., 1., 0.], [0.6, 0.8, 0.], [0., 0.1, -0.995]] {
            let steps: Vec<f32> = (0..=45).map(|e| up(f64::from(-e), rd)).collect();
            for (e, pair) in steps.windows(2).enumerate() {
                assert!(pair[1] <= pair[0] * 1.0001, "{rd:?} -{e}: {pair:?}");
            }
        }
        let night = Sky::new(atmo(r#"{"sun_elevation_deg":-40}"#), [0.; 3], 0., true);
        let zenith = night.radiance([0., 1., 0.], [0.5; 2]).0;
        let deep = Sky::new(atmo(r#"{"sun_elevation_deg":-40}"#), [0.; 3], 0., false);
        assert_eq!(deep.radiance([0., 1., 0.], [0.5; 2]).0, zenith);
        assert!(up(-40., [0., 1., 0.]) < 0.2 * up(3., [0., 1., 0.]));
    }

    #[test]
    fn clouds_follow_coverage_seed_and_rules_day_and_night() {
        let mut sky = Sky::new(
            atmo(r#"{"clouds":{"coverage":0.2}}"#),
            [0., 2., 0.],
            0.,
            false,
        );
        let view = |sky: &Sky| -> (Vec<[f32; 3]>, f32) {
            let rays: Vec<_> = (0..64)
                .map(|i| sky.radiance(direction(i, 8 + i % 16, 32), [0.5; 2]))
                .collect();
            (
                rays.iter().map(|r| r.0).collect(),
                rays.iter().map(|r| r.1).sum::<f32>() / 64.,
            )
        };
        let thin = view(&sky);
        let clouds = |text: &str| atmo(text).clouds;
        sky.atmo.clouds = clouds(r#"{"clouds":{"coverage":0.9}}"#);
        let thick = view(&sky);
        assert!(thick.1 < thin.1, "{} {}", thick.1, thin.1);
        sky.atmo.clouds = clouds(r#"{"clouds":{"coverage":0.9,"seed":7}}"#);
        let seeded = view(&sky);
        assert_ne!(seeded.0, thick.0);
        sky.atmo.clouds = clouds(r#"{"clouds":{"coverage":0.9,"seed":7,"layout":"rules"}}"#);
        let rules = view(&sky);
        assert_ne!(rules.0, seeded.0);

        (sky.night, sky.sun) = (true, [0.; 3]);
        let night = view(&sky);
        // Same shapes, far less light.
        assert_eq!(night.1, rules.1);
        let sum = |v: &[[f32; 3]]| v.iter().flatten().sum::<f32>();
        assert!(sum(&night.0) > 0. && sum(&night.0) < 0.5 * sum(&rules.0));
    }

    #[test]
    fn written_file_matches_the_worker_layout() {
        let dir = std::env::temp_dir().join(format!("ff_pt_sky_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (job, out) = (dir.join("job.json"), dir.join("sky.bin"));
        std::fs::write(&job, r#"{"width":512,"lighting":"night","atmosphere":{}}"#).unwrap();
        let _ = std::fs::remove_file(&out);
        bake(&job, &out).unwrap();
        assert!(bake(&job, &out).is_err(), "an existing file is kept");
        let bytes = std::fs::read(&out).unwrap();
        std::fs::write(&job, r#"{"lighting":"night"}"#).unwrap();
        assert!(bake(&job, &dir.join("none.bin")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();

        let (words, rest) = bytes.as_chunks::<4>();
        assert!(rest.is_empty());
        assert_eq!(words[..2], [1024u32.to_le_bytes(), 512u32.to_le_bytes()]);
        let n = 1024 * 512;
        assert_eq!(words.len(), 2 + 4 * n);
        let cdf: Vec<f32> = words[2 + 3 * n..]
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        assert!(cdf[0] >= 0. && cdf.windows(2).all(|p| p[0] <= p[1]));
        assert_eq!(cdf[n - 1], 1.);
    }
}
