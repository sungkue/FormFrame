use super::color;
use crate::{R, fail, json::*};

#[derive(Clone, Copy)]
pub(super) struct Sky {
    pub(super) horizon: Option<[u8; 3]>,
    pub(super) horizon_y: f64,
    pub(super) clouds: f64,
    pub(super) stars: f64,
    pub(super) seed: f64,
}

fn sky_hash(x: i32, y: i32) -> f64 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    h ^= h >> 15;
    h = h.wrapping_mul(0xc2b2_ae3d);
    ((h ^ (h >> 16)) & 0x00ff_ffff) as f64 / 16_777_215.0
}

fn sky_noise(u: f64, v: f64) -> f64 {
    let (xi, yi) = (u.floor() as i32, v.floor() as i32);
    let (fx, fy) = (u - u.floor(), v - v.floor());
    let (ux, uy) = (fx * fx * (3. - 2. * fx), fy * fy * (3. - 2. * fy));
    let a = sky_hash(xi, yi) + (sky_hash(xi + 1, yi) - sky_hash(xi, yi)) * ux;
    let b = sky_hash(xi, yi + 1) + (sky_hash(xi + 1, yi + 1) - sky_hash(xi, yi + 1)) * ux;
    a + (b - a) * uy
}

fn sky_fbm4(mut u: f64, mut v: f64) -> f64 {
    let (mut sum, mut amp) = (0., 0.52);
    for _ in 0..4 {
        sum += amp * sky_noise(u, v);
        let nu = u * 1.98 - v * 0.42 + 1.7;
        let nv = u * 0.42 + v * 1.98 - 2.3;
        u = nu;
        v = nv;
        amp *= 0.5;
    }
    sum
}

impl Sky {
    pub(super) fn parse(b: &J) -> R<Option<Self>> {
        let horizon = if b["horizon"] != J::Null {
            Some(color(&b["horizon"], "background.horizon")?)
        } else {
            None
        };
        let horizon_y = b["horizon_y"].opt_f(0.62)?;
        let clouds = b["clouds"].opt_f(0.0)?;
        let stars = b["stars"].opt_f(0.0)?;
        let seed = b["seed"].opt_f(0.0)?;
        if !(0.0..=1.).contains(&horizon_y)
            || !(0.0..=1.).contains(&clouds)
            || !(0.0..=1.).contains(&stars)
            || !seed.is_finite()
        {
            return fail("invalid sky parameters");
        }
        if horizon.is_some() || clouds > 0. || stars > 0. {
            Ok(Some(Self {
                horizon,
                horizon_y,
                clouds,
                stars,
                seed,
            }))
        } else {
            Ok(None)
        }
    }

    pub(super) fn render_rgb(self, [a, b]: [[u8; 3]; 2], w: usize, h: usize) -> Vec<u8> {
        let mut rgb_out = vec![0u8; w * h * 3];
        if w == 0 || h == 0 {
            return rgb_out;
        }
        let hor = self.horizon.unwrap_or(b);
        let inv_h = 1. / (h - 1).max(1) as f64;
        let inv_w = 1. / (w - 1).max(1) as f64;
        crate::parallel::rows(&mut rgb_out, w * 3, |y, row| {
            let ty = y as f64 * inv_h;
            let dh = ty - self.horizon_y;
            let band = if dh < 0. { 0.24 } else { 0.18 };
            let h_glow = if self.horizon.is_some() {
                (-(dh / band).powi(2)).exp()
            } else {
                0.
            };
            let fade_hor = ((self.horizon_y - ty) / 0.14).clamp(0., 1.);
            let star_fade = ((self.horizon_y - ty) / 0.35).clamp(0., 1.);
            let py = (self.horizon_y + 0.08 - ty).max(0.04);
            for (x, dst) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let tx = x as f64 * inv_w;
                let mut rgb = std::array::from_fn(|k| {
                    let base = a[k] as f64 * (1. - ty) + b[k] as f64 * ty;
                    base * (1. - h_glow) + hor[k] as f64 * h_glow
                });
                let mut cloud_mask = 0.;
                if self.clouds > 0. && ty < self.horizon_y + 0.08 {
                    let u = (tx - 0.5) / py * 1.15 + self.seed;
                    let v = 0.72 / py + self.seed * 0.63;
                    let warp_u = u + (sky_fbm4(u * 0.65, v * 0.65) - 0.5) * 0.85;
                    let warp_v = v + (sky_fbm4(u * 0.65 + 4.1, v * 0.65 - 3.2) - 0.5) * 0.85;
                    let n = sky_fbm4(warp_u, warp_v);
                    let thresh = 0.54 - self.clouds * 0.20;
                    cloud_mask = ((n - thresh) / 0.28).clamp(0., 1.) * fade_hor;
                    let light_n = sky_fbm4(warp_u, warp_v + 0.18);
                    let under_glow = (0.45 + 0.75 * (n - light_n).max(0.) * 3.).clamp(0., 1.);
                    for k in 0..3 {
                        let dark = b[k] as f64 * 0.62 + 6.;
                        let lit = hor[k] as f64 * 1.15 + 14.;
                        let c_col = dark + (lit - dark) * under_glow;
                        rgb[k] = rgb[k] * (1. - cloud_mask * 0.72) + c_col * (cloud_mask * 0.72);
                    }
                }
                if self.stars > 0. && ty < self.horizon_y - 0.04 {
                    let sx = (x / 2) as i32 + (self.seed * 31.0) as i32;
                    let sy = (y / 2) as i32 + (self.seed * 17.0) as i32;
                    let cell_r = sky_hash(sx * 3 + 11, sy * 5 - 7);
                    let sub_x = (x % 2) == ((cell_r * 13.0) as usize & 1);
                    let sub_y = (y % 2) == ((cell_r * 29.0) as usize & 1);
                    if sub_x && sub_y && cell_r > 1. - self.stars * 0.014 {
                        let tw = ((cell_r - (1. - self.stars * 0.014))
                            / (self.stars * 0.014).max(1e-4))
                        .clamp(0., 1.)
                            * star_fade
                            * (1. - cloud_mask * 0.92);
                        let temp = sky_hash(sx + 97, sy - 41);
                        let star_rgb = [
                            (150. + 65. * temp) * tw,
                            (165. + 35. * temp) * tw,
                            (225. - 35. * temp) * tw,
                        ];
                        for k in 0..3 {
                            rgb[k] += star_rgb[k];
                        }
                    }
                }
                *dst = rgb.map(|v| v.clamp(0., 255.).round() as u8);
            }
        });
        rgb_out
    }
}
