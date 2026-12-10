use super::CameraBasis;
use crate::{R, fail, json::*};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudConfig {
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
    pub sun_elevation_deg: f32,
    pub sun_azimuth_deg: f32,
    pub sun_dir: [f32; 3],
    pub sun_color: [f32; 3],
    pub haze_density: f32,
    pub height_fog_density: f32,
    pub height_fog_falloff: f32,
    pub height_fog_base_y: f32,
    pub volumetric_scatter: f32,
    pub clouds: Option<CloudConfig>,
}

/// Physical Rayleigh + Mie + ozone slant-path solar transmittance normalized to 45° reference elevation.
pub fn sun_transmittance(elev_deg: f32) -> [f32; 3] {
    let airmass = |deg: f32| -> f32 {
        let clamped = deg.clamp(0.0, 90.0);
        let s = clamped.to_radians().sin().max(0.02);
        1.0 / (s + 0.15 * (clamped + 3.885).powf(-1.253))
    };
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
    pub fn parse(j: &J) -> R<Option<Self>> {
        let Some(j) = crate::film::configured(j) else {
            return Ok(None);
        };
        if !matches!(j, J::Obj(_)) {
            return fail(
                "atmosphere must be an object, or false to turn a preset's atmosphere off",
            );
        }
        let sun_elevation_deg = j["sun_elevation_deg"].opt_f(15.0)?;
        let sun_azimuth_deg = j["sun_azimuth_deg"].opt_f(-145.0)?;
        let haze_density = j["haze_density"].opt_f(0.00036)?;
        let height_fog_density = j["height_fog_density"].opt_f(0.0005)?;
        let height_fog_falloff = j["height_fog_falloff"].opt_f(0.03)?;
        let height_fog_base_y = j["height_fog_base_y"].opt_f(0.0)?;
        let volumetric_scatter = j["volumetric_scatter"].opt_f(0.45)?;
        if !sun_elevation_deg.is_finite()
            || !(-5.0..=90.0).contains(&sun_elevation_deg)
            || !sun_azimuth_deg.is_finite()
            || !(-360.0..=360.0).contains(&sun_azimuth_deg)
            || !haze_density.is_finite()
            || !(0.0..=0.05).contains(&haze_density)
            || !height_fog_density.is_finite()
            || !(0.0..=0.1).contains(&height_fog_density)
            || !height_fog_falloff.is_finite()
            || !(0.001..=2.0).contains(&height_fog_falloff)
            || !height_fog_base_y.is_finite()
            || !volumetric_scatter.is_finite()
            || !(0.0..=4.0).contains(&volumetric_scatter)
        {
            return fail("atmosphere parameter out of documented range");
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
                if !(0.0..=1.0).contains(&coverage)
                    || !(0.0..=1.0).contains(&erosion)
                    || !(0.0..=1.0).contains(&alto)
                    || !(0.0..=1.0).contains(&cirrus)
                    || !(0.0..=1.0).contains(&storm)
                    || !(0.0..=1.0).contains(&shadow_strength)
                    || !seed.is_finite()
                    || !speed.is_finite()
                    || !(0.0..=100.0).contains(&speed)
                {
                    return fail("atmosphere.clouds parameter out of documented range");
                }
                Some(CloudConfig {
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
            sun_elevation_deg: elev,
            sun_azimuth_deg: azim,
            sun_dir: sun_direction(elev, azim),
            sun_color: sun_transmittance(elev),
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
    let cell = fbm4_atmo(wq_x, wq_z);
    let mass = fbm4_atmo(wq_x * 0.37 + 0.71, wq_z * 0.37 + 0.23);
    let merged = ((mass - 0.42) / 0.38).clamp(0.0, 1.0) * 0.55;
    let thresh = 0.68 - c.coverage * 0.42;
    let cov = ((cell.max(merged) - thresh) / 0.28).clamp(0.0, 1.0);
    (1.0 - cov * c.shadow_strength).clamp(0.15, 1.0)
}

fn hg_phase(cos_t: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = (1.0 + g2 - 2.0 * g * cos_t).max(0.01);
    (1.0 - g2) / (4.0 * std::f32::consts::PI * denom * denom.sqrt())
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
    let sd = atmo.sun_dir;
    let sc = atmo.sun_color;
    let storm = atmo.clouds.map_or(0.0, |c| c.storm);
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
            let elev = rd[1].clamp(0.0, 1.0);
            let zenith_t = elev.powf(0.45);
            let haze_col = directional_haze_color(rd, sd, sc);
            let zenith_col = [
                0.14 * (1.0 - storm * 0.45),
                0.26 * (1.0 - storm * 0.42),
                0.52 * (1.0 - storm * 0.30),
            ];
            let mut sky = std::array::from_fn(|k| {
                haze_col[k] * 0.85 * (1.0 - zenith_t) + zenith_col[k] * zenith_t
            });
            let cos_t = (rd[0] * sd[0] + rd[1] * sd[1] + rd[2] * sd[2]).clamp(-1.0, 1.0);
            let mie = hg_phase(cos_t, 0.72) * 0.65 + hg_phase(cos_t, 0.96) * 0.35;
            for (k, c) in sky.iter_mut().enumerate() {
                *c += sc[k] * mie * 0.75 * (1.0 - storm * 0.55);
            }
            if cos_t > 0.9992 {
                let disc = ((cos_t - 0.9992) / 0.0007).clamp(0.0, 1.0);
                for (k, c) in sky.iter_mut().enumerate() {
                    *c += sc[k] * disc * 9.0 * (1.0 - storm * 0.8);
                }
            }
            if let Some(cl) = atmo.clouds
                && rd[1] > 0.015
                && cl.coverage > 0.01
            {
                let t_hit = 1400.0 / rd[1].max(0.06);
                let px = rd[0] * t_hit + time * cl.speed * 18.0 + cl.seed * 131.0;
                let pz = rd[2] * t_hit + cl.seed * 97.0;
                let wq_x = px * 0.00018;
                let wq_z = pz * 0.00018;
                let n = fbm4_atmo(wq_x, wq_z);
                let m = fbm4_atmo(wq_x * 0.37 + 0.71, wq_z * 0.37 + 0.23);
                let cov = ((n.max(((m - 0.42) / 0.38).clamp(0.0, 1.0) * 0.55)
                    - (0.68 - cl.coverage * 0.42))
                    / 0.28)
                    .clamp(0.0, 1.0);
                let fade = ((rd[1] - 0.015) / 0.10).clamp(0.0, 1.0);
                let a = (cov * fade * 0.88).clamp(0.0, 0.95);
                let lit_n = fbm4_atmo(wq_x + sd[0] * 0.25, wq_z + sd[2] * 0.25);
                let ms = (0.45 + 0.85 * (n - lit_n).max(0.0) * 3.0 + hg_phase(cos_t, 0.75) * 0.6)
                    .clamp(0.15, 2.0);
                for (k, c) in sky.iter_mut().enumerate() {
                    let c_dark = 0.16 * (1.0 - storm * 0.45) + haze_col[k] * 0.22;
                    let c_lit = sc[k] * ms * 1.15 * (1.0 - storm * 0.35);
                    *c = *c * (1.0 - a) + (c_dark + c_lit) * a;
                }
            }
            *dst = clamp_lum(sky, 14.0);
        }
    });
    out
}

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
) {
    if w == 0 || h == 0 || hdr.len() != w * h {
        return;
    }
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let focal = cam.focal.max(1.0) as f32;
    let sd = atmo.sun_dir;
    let sc = atmo.sun_color;
    crate::parallel::rows(hdr, w, |y, row| {
        let sy = cy - (y as f32 + 0.5);
        for (x, pixel) in row.iter_mut().enumerate() {
            let i = y * w + x;
            if z[i] <= 0.0 {
                *pixel = clamp_lum(*pixel, 14.0);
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
            let c_shad = atmo
                .clouds
                .as_ref()
                .map_or(1.0, |c| cloud_shadow_factor_2d(wx, wz, sd, c, time));
            let em = emission.get(i).copied().unwrap_or([0.0; 3]);
            let mut col = [
                (pixel[0] - em[0]).max(0.0) * c_shad + em[0],
                (pixel[1] - em[1]).max(0.0) * c_shad + em[1],
                (pixel[2] - em[2]).max(0.0) * c_shad + em[2],
            ];
            let h_rel = (wy - atmo.height_fog_base_y).max(0.0);
            let h_den = atmo.height_fog_density * (-h_rel * atmo.height_fog_falloff).exp();
            let optical = ((atmo.haze_density + h_den) * d).clamp(0.0, 8.0);
            let fog_t = 1.0 - (-optical).exp();
            let haze_col = directional_haze_color([rx, ry, rz], sd, sc);
            let cos_t = (rx * sd[0] + ry * sd[1] + rz * sd[2]).clamp(-1.0, 1.0);
            let scatter = atmo.volumetric_scatter
                * (1.0 - (-d * 0.002).exp())
                * (0.25 + 0.75 * hg_phase(cos_t, 0.65));
            for k in 0..3 {
                col[k] = col[k] * (1.0 - fog_t) + haze_col[k] * fog_t + sc[k] * scatter * 0.25;
            }
            *pixel = clamp_lum(col, 14.0);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
