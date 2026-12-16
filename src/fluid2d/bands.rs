// Mean heights (m) of the three lifted bands, from `distribution` in columns.comp.
const LIFTED_Y: [f32; 3] = [0.54, 0.94, 1.35];
// Exchange rates (1/m) through the three faces between bands, from mist.comp PASS 5.
const BAND_RISE: [f32; 3] = [1.85, 1.5, 1.24];
const BAND_FALL: [f32; 3] = [1.9, 1.65, 1.5];

impl FluidGrid {
    /// Moves the four height bands and rewrites `gas[1]` from them. Reads `gas2`, which must
    /// still hold the advected gas from before this step's injection.
    fn advance_bands(&mut self, dt: f64, cfg: &Fluid2dConfig) {
        fn mix(a: [f32; 9], b: [f32; 9], t: f32) -> [f32; 9] {
            std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
        }
        fn sample(buf: &[[f32; 4]], n: usize, x: f32, y: f32, k: usize) -> f32 {
            let inside = -0.5..=n as f32 - 0.5;
            if !inside.contains(&x) || !inside.contains(&y) {
                return 0.0;
            }
            let last = (n - 1) as f32;
            let (x, y) = (x.clamp(0.0, last), y.clamp(0.0, last));
            let (x0, y0) = (x as usize, y as usize);
            let (x1, y1) = ((x0 + 1).min(n - 1), (y0 + 1).min(n - 1));
            let (fx, fy) = (x - x0 as f32, y - y0 as f32);
            let a = buf[y0 * n + x0][k] * (1.0 - fx) + buf[y0 * n + x1][k] * fx;
            let b = buf[y1 * n + x0][k] * (1.0 - fx) + buf[y1 * n + x1][k] * fx;
            a * (1.0 - fy) + b * fy
        }

        let (nv, n) = (self.vel_n, self.gas_n);
        let curl = (nv as f64 / (2.0 * self.size_m)) as f32;
        let cells_per_m = n as f64 / self.size_m;
        let step = (dt * cells_per_m) as f32;
        let shift = [0, 1].map(|a| ((self.window[a] - self.was_window[a]) * cells_per_m) as f32);
        let keep = (-cfg.thin * dt).exp().max(1e-20);
        let sink = 1.0 - (-cfg.sink_rate * dt).exp();
        let band_y = volume_centres(cfg);
        let ground = band_y[0];
        let inv_scale = (LIFTED_Y[2] - ground.min(0.45)) / (band_y[3] - ground);
        let Self {
            vel,
            air4,
            bands,
            bands_tmp,
            gas,
            gas2,
            ..
        } = self;

        // Velocity x of each band, velocity z of each band, vertical w.
        let node = |x: usize, y: usize| -> [f32; 9] {
            let (u, a) = (vel[y * nv + x], air4[y * nv + x]);
            let (west, east) = (
                air4[y * nv + x.saturating_sub(1)],
                air4[y * nv + (x + 1).min(nv - 1)],
            );
            let (south, north) = (
                air4[y.saturating_sub(1) * nv + x],
                air4[(y + 1).min(nv - 1) * nv + x],
            );
            std::array::from_fn(|k| match k {
                0 => u[0] as f32,
                1..=3 => u[0] as f32 + (north[k] - south[k]) * curl,
                4 => u[1] as f32,
                5..=7 => u[1] as f32 - (east[k - 4] - west[k - 4]) * curl,
                _ => a[0],
            })
        };
        let locate = |i: usize| {
            let t = ((i as f32 + 0.5) * nv as f32 / n as f32 - 0.5).clamp(0.0, (nv - 1) as f32);
            let i0 = t as usize;
            (i0, (i0 + 1).min(nv - 1), t - i0 as f32)
        };

        for y in 0..n {
            let (y0, y1, fy) = locate(y);
            let column = |x: usize| mix(node(x, y0), node(x, y1), fy);
            let (mut left, mut right, mut cached) = ([0.0; 9], [0.0; 9], None);
            for x in 0..n {
                let i = y * n + x;
                let [dens, moment] = gas[i];
                if dens <= 1e-6 {
                    bands_tmp[i] = [0.0; 4];
                    continue;
                }
                let (x0, x1, fx) = locate(x);
                if cached != Some(x0) {
                    left = if x0 > 0 && cached == Some(x0 - 1) {
                        right
                    } else {
                        column(x0)
                    };
                    right = column(x1);
                    cached = Some(x0);
                }
                let flow = mix(left, right, fx);
                let mut m: [f32; 4] = std::array::from_fn(|k| {
                    let sx = x as f32 + shift[0] - flow[k] * step;
                    let sy = y as f32 + shift[1] - flow[k + 4] * step;
                    sample(bands, n, sx, sy, k)
                });

                // Undo this step's thinning and sinking to recover what the vents added, and how high.
                let [old, old_moment] = gas2[i];
                let before = dens / keep;
                let high = (moment / dens - cfg.settle_y * sink) / (1.0 - sink).max(1e-6);
                let added = (before - old).max(0.0);
                let mut fresh = (added * keep) as f32;
                let mut fresh_y = ((high * before - old_moment) / added.max(1e-12)) as f32;
                let sum: f32 = m.iter().sum();
                let mut scale = 0.0;
                if sum > 1e-6 {
                    scale = (dens as f32 - fresh).max(0.0) / sum;
                } else {
                    (fresh, fresh_y) = (dens as f32, high as f32);
                }
                m = m.map(|q| q * scale);
                // Split new gas between its two nearest bands, which keeps its mean height.
                let h = fresh_y.clamp(band_y[0], band_y[3]);
                let b = (1..3).take_while(|&b| h > band_y[b]).count();
                let t = (h - band_y[b]) / (band_y[b + 1] - band_y[b]);
                m[b] += fresh * (1.0 - t);
                m[b + 1] += fresh * t;

                let lift = flow[8] * dt as f32 * inv_scale;
                let flux: [f32; 3] = std::array::from_fn(|k| {
                    m[k] * (lift.max(0.0) * BAND_RISE[k]).min(0.45)
                        - m[k + 1]
                            * ((-lift).max(0.0) * BAND_FALL[k]
                                + sink as f32 * (band_y[k + 1] - ground)
                                    / (band_y[k + 1] - band_y[k]))
                                .min(0.45)
                });
                for k in 0..3 {
                    m[k] -= flux[k];
                    m[k + 1] += flux[k];
                }
                gas[i][1] = (0..4).map(|k| f64::from(m[k] * band_y[k])).sum();
                bands_tmp[i] = m;
            }
        }
        std::mem::swap(bands, bands_tmp);
    }
}
